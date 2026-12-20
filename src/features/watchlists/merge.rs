//! One immediate watchlist merge.

use super::item_order::ItemOrderMode;
use super::storage::{
    bump_revision, immediate, items, read_next_rotation_position, stamp_last_added, update_watchlists,
};
use super::{MediaType, Watchlists};
use crate::database::entities::{lineup_watchlists, watchlist_items, watchlists};
use sea_orm::{
    ActiveModelTrait,
    ActiveValue::NotSet,
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, IntoActiveModel, QueryFilter, Set, TransactionTrait,
    sea_query::{Alias, Expr, ExprTrait, Func, OnConflict, Query},
};
use std::collections::{HashMap, HashSet};

const MERGE_INSERT_CHUNK_SIZE: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WatchlistId(i64);
impl WatchlistId {
    pub const fn get(self) -> i64 {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewWatchlistName(String);
impl NewWatchlistName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeTarget {
    Existing(WatchlistId),
    New(NewWatchlistName),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRequest {
    pub sources: Vec<WatchlistId>,
    pub target: MergeTarget,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeInput {
    pub source_watchlist_ids: Vec<i64>,
    pub target: MergeInputTarget,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeInputTarget {
    Existing(i64),
    New(String),
}
crate::http::str_enum!(pub enum MergeRejectionCode { ValidationError => "validation_error", NotFound => "not_found" });

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeRejection {
    pub code: MergeRejectionCode,
    pub message: String,
}
impl MergeRejection {
    pub const NOT_FOUND_MESSAGE: &'static str = "One or more watchlists were not found.";
    fn validation(message: impl Into<String>) -> Self {
        Self { code: MergeRejectionCode::ValidationError, message: message.into() }
    }
    fn not_found() -> Self {
        Self { code: MergeRejectionCode::NotFound, message: Self::NOT_FOUND_MESSAGE.to_owned() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MergeOutcome {
    Merged { target_id: i64, deleted_source_ids: Vec<i64> },
    Rejected(MergeRejection),
}

impl TryFrom<MergeInput> for MergeRequest {
    type Error = MergeRejection;
    fn try_from(input: MergeInput) -> Result<Self, Self::Error> {
        if input.source_watchlist_ids.is_empty() {
            return Err(MergeRejection::validation("At least one source watchlist must be selected"));
        }
        let parse_id = |id: i64| {
            (id > 0)
                .then_some(WatchlistId(id))
                .ok_or_else(|| MergeRejection::validation("Number must be greater than 0"))
        };
        let sources = input.source_watchlist_ids.into_iter().map(parse_id).collect::<Result<Vec<_>, _>>()?;
        let target = match input.target {
            MergeInputTarget::Existing(id) => MergeTarget::Existing(parse_id(id)?),
            MergeInputTarget::New(name) => {
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    return Err(MergeRejection::validation("Name is required"));
                }
                MergeTarget::New(NewWatchlistName(trimmed.to_owned()))
            }
        };
        Ok(Self { sources, target })
    }
}

impl Watchlists {
    pub async fn merge(&self, request: MergeRequest) -> Result<MergeOutcome, DbErr> {
        let transaction = self.0.begin_with_options(immediate()).await?;
        let outcome = apply(&transaction, &request).await;
        match outcome {
            Ok(merged @ MergeOutcome::Merged { .. }) => {
                transaction.commit().await?;
                Ok(merged)
            }
            Ok(rejected) => {
                transaction.rollback().await?;
                Ok(rejected)
            }
            Err(error) => {
                let _ = transaction.rollback().await;
                Err(error)
            }
        }
    }
}

fn unique_ids(ids: impl IntoIterator<Item = i64>) -> Vec<i64> {
    let mut seen = HashSet::new();
    ids.into_iter().filter(|id| seen.insert(*id)).collect()
}

#[derive(Clone, Copy, sea_orm::DerivePartialModel)]
#[sea_orm(entity = "watchlists::Entity", from_query_result)]
struct Participant {
    id: i64,
    item_order_mode: ItemOrderMode,
}

async fn apply(connection: &impl ConnectionTrait, request: &MergeRequest) -> Result<MergeOutcome, DbErr> {
    let source_list = unique_ids(request.sources.iter().copied().map(WatchlistId::get));
    let ids: Vec<i64> = match request.target {
        MergeTarget::Existing(id) if !source_list.contains(&id.get()) => {
            std::iter::once(id.get()).chain(source_list.iter().copied()).collect()
        }
        _ => source_list.clone(),
    };
    let rows: Vec<Participant> = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .into_partial_model()
        .all(connection)
        .await?;
    let by_id: HashMap<i64, Participant> = rows.into_iter().map(|row| (row.id, row)).collect();
    if by_id.len() != ids.len() {
        return Ok(MergeOutcome::Rejected(MergeRejection::not_found()));
    }
    let participants: Vec<Participant> = ids.iter().filter_map(|id| by_id.get(id).copied()).collect();
    let custom = participants.iter().any(|participant| participant.item_order_mode == ItemOrderMode::Custom);
    let target_id = match &request.target {
        MergeTarget::Existing(id) => id.get(),
        MergeTarget::New(name) => {
            let position = read_next_rotation_position(connection).await?;
            watchlists::ActiveModel {
                name: Set(name.as_str().to_owned()),
                description: Set(Some("Merged watchlist".to_owned())),
                paused_at: Set(None),
                last_watched_at: Set(Some(position.clone())),
                rotation_entry_position: Set(Some(position)),
                ..Default::default()
            }
            .insert(connection)
            .await?
            .id
        }
    };
    let source_ids: Vec<i64> = source_list.into_iter().filter(|id| *id != target_id).collect();
    if !source_ids.is_empty() {
        use lineup_watchlists::{Column, Entity};
        let select = Query::select()
            .column(Column::LineupId)
            .expr(Expr::val(target_id))
            .from(Entity)
            .and_where(Expr::col(Column::WatchlistId).is_in(source_ids.iter().copied()))
            .to_owned();
        let mut insert = Query::insert();
        insert
            .into_table(Entity)
            .columns([Column::LineupId, Column::WatchlistId])
            .select_from(select)
            .map_err(|error| DbErr::Custom(error.to_string()))?
            .on_conflict(OnConflict::columns([Column::LineupId, Column::WatchlistId]).do_nothing().to_owned());
        connection.execute(&insert).await?;
    }
    let changed = if custom {
        merge_custom(connection, &participants, target_id).await?
    } else {
        merge_release(connection, &source_ids, target_id).await?
    };
    if changed {
        stamp_last_added(connection, target_id).await?;
    }
    bump_revision(connection, target_id).await?;
    if !source_ids.is_empty() {
        watchlists::Entity::delete_many()
            .filter(watchlists::Column::Id.is_in(source_ids.iter().copied()))
            .exec(connection)
            .await?;
    }
    Ok(MergeOutcome::Merged { target_id, deleted_source_ids: source_ids })
}

async fn merge_release(connection: &impl ConnectionTrait, source_ids: &[i64], target_id: i64) -> Result<bool, DbErr> {
    use watchlist_items::{Column as C, Entity};
    if source_ids.is_empty() {
        return Ok(false);
    }
    const SHARED: [C; 12] = [
        C::TmdbId,
        C::Source,
        C::MediaType,
        C::Title,
        C::ParentId,
        C::ParentTitle,
        C::Season,
        C::Episode,
        C::PosterPath,
        C::ReleaseDate,
        C::VoteAverage,
        C::Runtime,
    ];
    let select = Query::select()
        .expr(Expr::val(target_id))
        .columns(SHARED)
        .expr(Expr::val(Option::<i64>::None))
        .expr(Func::coalesce([Expr::col(C::IsWatched), Expr::val(0)]))
        .columns([C::Authors, C::AddedAt])
        .from(Entity)
        .and_where(Expr::col(C::WatchlistId).is_in(source_ids.iter().copied()))
        .to_owned();
    let merged_watched = Func::cust("MAX")
        .arg(Func::coalesce([Expr::col((Entity, C::IsWatched)), Expr::val(0)]))
        .arg(Func::coalesce([Expr::col((Alias::new("excluded"), C::IsWatched)), Expr::val(0)]));
    let mut columns = vec![C::WatchlistId];
    columns.extend(SHARED);
    columns.extend([C::CustomRank, C::IsWatched, C::Authors, C::AddedAt]);
    let mut insert = Query::insert();
    insert
        .into_table(Entity)
        .columns(columns)
        .select_from(select)
        .map_err(|error| DbErr::Custom(error.to_string()))?
        .on_conflict(
            OnConflict::columns([C::WatchlistId, C::TmdbId, C::MediaType])
                .value(C::IsWatched, merged_watched)
                .to_owned(),
        );
    Ok(connection.execute(&insert).await?.rows_affected() > 0)
}

async fn merge_custom(
    connection: &impl ConnectionTrait,
    participants: &[Participant],
    target_id: i64,
) -> Result<bool, DbErr> {
    let mut merged: Vec<watchlist_items::Model> = Vec::new();
    let mut positions = HashMap::<(String, MediaType), usize>::new();
    for participant in participants {
        for item in items(connection, participant.id, participant.item_order_mode, None).await? {
            let key = (item.tmdb_id.clone(), item.media_type);
            if let Some(&position) = positions.get(&key) {
                merged[position].is_watched |= item.is_watched;
            } else {
                positions.insert(key, merged.len());
                merged.push(item);
            }
        }
    }
    watchlist_items::Entity::delete_many()
        .filter(watchlist_items::Column::WatchlistId.eq(target_id))
        .exec(connection)
        .await?;
    for (chunk_index, chunk) in merged.chunks(MERGE_INSERT_CHUNK_SIZE).enumerate() {
        let base_rank = (chunk_index * MERGE_INSERT_CHUNK_SIZE) as i64 + 1;
        let models = chunk.iter().enumerate().map(|(offset, item)| {
            let mut active = item.clone().into_active_model();
            active.id = NotSet;
            active.watchlist_id = Set(target_id);
            active.custom_rank = Set(Some(base_rank + offset as i64));
            active
        });
        watchlist_items::Entity::insert_many(models).exec_without_returning(connection).await?;
    }
    update_watchlists()
        .col_expr(watchlists::Column::ItemOrderMode, Expr::val(ItemOrderMode::Custom))
        .filter(watchlists::Column::Id.eq(target_id))
        .exec(connection)
        .await?;
    Ok(!merged.is_empty())
}
