use super::super::format::display_year_str;
use super::super::{ItemOrderMode, WatchlistItem, storage};
use crate::database::entities::watchlist_items::{Column, Entity};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder, QuerySelect, Select,
    sea_query::{Expr, ExprTrait, Func, Order, SimpleExpr},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SortKey {
    pub id: i64,
    pub release_date: Option<String>,
    pub custom_rank: Option<i64>,
}

impl SortKey {
    pub(crate) fn from_item(item: &WatchlistItem) -> Self {
        Self { id: item.id, release_date: item.release_date.clone(), custom_rank: item.custom_rank }
    }

    pub(crate) fn cmp_in_mode(&self, other: &Self, mode: ItemOrderMode) -> std::cmp::Ordering {
        let missing = |date: &Option<String>| i32::from(date.as_deref().is_none_or(str::is_empty));
        let release_cmp = || {
            missing(&self.release_date)
                .cmp(&missing(&other.release_date))
                .then_with(|| self.release_date.cmp(&other.release_date))
                .then_with(|| self.id.cmp(&other.id))
        };
        match mode {
            ItemOrderMode::Release => release_cmp(),
            ItemOrderMode::Custom => self
                .custom_rank
                .is_none()
                .cmp(&other.custom_rank.is_none())
                .then_with(|| self.custom_rank.cmp(&other.custom_rank))
                .then_with(release_cmp),
        }
    }
}

/// Literal expression matching `idx_watchlist_items_*` expression indexes (SQLite cannot match bound parameters).
pub(super) fn missing_date_expr() -> SimpleExpr {
    Expr::cust("CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END")
}

pub(crate) fn after_key(mode: ItemOrderMode, key: &SortKey) -> SimpleExpr {
    let release_after = release_after_expr(key.release_date.as_deref(), key.id);
    match mode {
        ItemOrderMode::Release => release_after,
        ItemOrderMode::Custom => match key.custom_rank {
            Some(rank) => Expr::col(Column::CustomRank)
                .is_null()
                .or(Expr::col(Column::CustomRank).gt(rank))
                .or(Expr::col(Column::CustomRank).eq(rank).and(release_after)),
            None => Expr::col(Column::CustomRank).is_null().and(release_after),
        },
    }
}

pub(crate) fn before_key(mode: ItemOrderMode, key: &SortKey) -> SimpleExpr {
    let release_before = release_before_expr(key.release_date.as_deref(), key.id);
    match mode {
        ItemOrderMode::Release => release_before,
        ItemOrderMode::Custom => match key.custom_rank {
            Some(rank) => Expr::col(Column::CustomRank).is_not_null().and(
                Expr::col(Column::CustomRank).lt(rank).or(Expr::col(Column::CustomRank).eq(rank).and(release_before)),
            ),
            None => Expr::col(Column::CustomRank)
                .is_not_null()
                .or(Expr::col(Column::CustomRank).is_null().and(release_before)),
        },
    }
}

pub(super) fn release_after_expr(release_date: Option<&str>, id: i64) -> SimpleExpr {
    let missing = missing_date_expr();
    match release_date {
        Some(date) if !date.is_empty() => missing.clone().gt(0_i32).or(missing.eq(0_i32).and(
            Expr::col(Column::ReleaseDate)
                .gt(date)
                .or(Expr::col(Column::ReleaseDate).eq(date).and(Expr::col(Column::Id).gt(id))),
        )),
        None => missing.eq(1_i32).and(
            Expr::col(Column::ReleaseDate)
                .is_not_null()
                .or(Expr::col(Column::ReleaseDate).is_null().and(Expr::col(Column::Id).gt(id))),
        ),
        Some(_) => missing.eq(1_i32).and(Expr::col(Column::ReleaseDate).eq("")).and(Expr::col(Column::Id).gt(id)),
    }
}

pub(super) fn release_before_expr(release_date: Option<&str>, id: i64) -> SimpleExpr {
    let missing = missing_date_expr();
    match release_date {
        Some(date) if !date.is_empty() => missing.eq(0_i32).and(
            Expr::col(Column::ReleaseDate)
                .lt(date)
                .or(Expr::col(Column::ReleaseDate).eq(date).and(Expr::col(Column::Id).lt(id))),
        ),
        None => missing
            .clone()
            .eq(0_i32)
            .or(missing.eq(1_i32).and(Expr::col(Column::ReleaseDate).is_null()).and(Expr::col(Column::Id).lt(id))),
        Some(_) => missing.clone().eq(0_i32).or(missing.eq(1_i32).and(
            Expr::col(Column::ReleaseDate)
                .is_null()
                .or(Expr::col(Column::ReleaseDate).eq("").and(Expr::col(Column::Id).lt(id))),
        )),
    }
}

pub(crate) fn apply_reverse_order(mode: ItemOrderMode, mut query: Select<Entity>) -> Select<Entity> {
    for expr in mode.order_exprs() {
        query = query.order_by(expr, Order::Desc);
    }
    query
}

/// Applies `ORDER BY` omitting the leading expression already fixed by a partition equality predicate,
/// avoiding SQLite `USE TEMP B-TREE FOR ORDER BY` on expression indexes.
fn apply_partition_order(mode: ItemOrderMode, query: Select<Entity>, direction: Order) -> Select<Entity> {
    match mode {
        ItemOrderMode::Release => {
            query.order_by(Column::ReleaseDate, direction.clone()).order_by(Column::Id, direction)
        }
        ItemOrderMode::Custom => query
            .order_by(Column::CustomRank, direction.clone())
            .order_by(missing_date_expr(), direction.clone())
            .order_by(Column::ReleaseDate, direction.clone())
            .order_by(Column::Id, direction),
    }
}

pub(crate) fn base_filtered(watchlist_id: i64, normalized_query: &str) -> Select<Entity> {
    let mut query = Entity::find().filter(Column::WatchlistId.eq(watchlist_id));
    if !normalized_query.is_empty() {
        query = query.filter(storage::text_match_expr(normalized_query));
    }
    query
}

/// Fetches up to `limit` rows strictly after `after` using conjunctive B-tree seeks per sort partition.
pub(crate) async fn fetch_page_after<C: ConnectionTrait>(
    database: &C,
    base: impl Fn() -> Select<Entity>,
    mode: ItemOrderMode,
    after: Option<&SortKey>,
    limit: usize,
) -> Result<Vec<WatchlistItem>, DbErr> {
    let Some(key) = after else {
        return mode.apply_order(base()).limit(limit as u64).all(database).await;
    };
    match mode {
        ItemOrderMode::Release => {
            if let Some(date) = key.release_date.as_deref().filter(|value| !value.is_empty()) {
                let mut items = apply_partition_order(mode, base(), Order::Asc)
                    .filter(missing_date_expr().eq(0_i32))
                    .filter(Column::ReleaseDate.gte(date))
                    .filter(Expr::col(Column::ReleaseDate).gt(date).or(Expr::col(Column::Id).gt(key.id)))
                    .limit(limit as u64)
                    .all(database)
                    .await?;
                if items.len() < limit {
                    let remaining = (limit - items.len()) as u64;
                    let trailing = apply_partition_order(mode, base(), Order::Asc)
                        .filter(missing_date_expr().eq(1_i32))
                        .limit(remaining)
                        .all(database)
                        .await?;
                    items.extend(trailing);
                }
                return Ok(items);
            }
            apply_partition_order(mode, base(), Order::Asc)
                .filter(after_key(mode, key))
                .limit(limit as u64)
                .all(database)
                .await
        }
        ItemOrderMode::Custom => {
            if let Some(rank) = key.custom_rank {
                let release_after = release_after_expr(key.release_date.as_deref(), key.id);
                let mut items = apply_partition_order(mode, base(), Order::Asc)
                    .filter(Expr::col(Column::CustomRank).is_null().eq(false))
                    .filter(Column::CustomRank.gte(rank))
                    .filter(
                        Expr::col(Column::CustomRank)
                            .gt(rank)
                            .or(Expr::col(Column::CustomRank).eq(rank).and(release_after)),
                    )
                    .limit(limit as u64)
                    .all(database)
                    .await?;
                if items.len() < limit {
                    let remaining = (limit - items.len()) as u64;
                    let trailing = apply_partition_order(mode, base(), Order::Asc)
                        .filter(Expr::col(Column::CustomRank).is_null().eq(true))
                        .limit(remaining)
                        .all(database)
                        .await?;
                    items.extend(trailing);
                }
                return Ok(items);
            }
            mode.apply_order(base()).filter(after_key(mode, key)).limit(limit as u64).all(database).await
        }
    }
}

/// Finds the single closest row strictly before `before` using a conjunctive reverse B-tree seek.
pub(crate) async fn find_prev_before<C: ConnectionTrait>(
    database: &C,
    base: impl Fn() -> Select<Entity>,
    mode: ItemOrderMode,
    before: &SortKey,
) -> Result<Option<WatchlistItem>, DbErr> {
    match mode {
        ItemOrderMode::Release => {
            if let Some(date) = before.release_date.as_deref().filter(|value| !value.is_empty()) {
                return apply_partition_order(mode, base(), Order::Desc)
                    .filter(missing_date_expr().eq(0_i32))
                    .filter(Column::ReleaseDate.lte(date))
                    .filter(Expr::col(Column::ReleaseDate).lt(date).or(Expr::col(Column::Id).lt(before.id)))
                    .limit(1)
                    .one(database)
                    .await;
            }
            let same_partition = apply_partition_order(mode, base(), Order::Desc)
                .filter(missing_date_expr().eq(1_i32))
                .filter(before_key(mode, before))
                .limit(1)
                .one(database)
                .await?;
            if same_partition.is_some() {
                return Ok(same_partition);
            }
            apply_partition_order(mode, base(), Order::Desc)
                .filter(missing_date_expr().eq(0_i32))
                .limit(1)
                .one(database)
                .await
        }
        ItemOrderMode::Custom => {
            if let Some(rank) = before.custom_rank {
                return apply_partition_order(mode, base(), Order::Desc)
                    .filter(Expr::col(Column::CustomRank).is_null().eq(false))
                    .filter(Column::CustomRank.lte(rank))
                    .filter(before_key(mode, before))
                    .limit(1)
                    .one(database)
                    .await;
            }
            let same_partition = apply_partition_order(mode, base(), Order::Desc)
                .filter(Expr::col(Column::CustomRank).is_null().eq(true))
                .filter(release_before_expr(before.release_date.as_deref(), before.id))
                .limit(1)
                .one(database)
                .await?;
            if same_partition.is_some() {
                return Ok(same_partition);
            }
            apply_partition_order(mode, base(), Order::Desc)
                .filter(Expr::col(Column::CustomRank).is_null().eq(false))
                .limit(1)
                .one(database)
                .await
        }
    }
}

fn watched_dated_range_filter(
    watchlist_id: i64,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> Select<Entity> {
    let mut query = base_filtered(watchlist_id, normalized_query)
        .filter(Column::IsWatched.eq(true))
        .filter(missing_date_expr().eq(0_i32));
    if let Some(lower_key) = lower
        && let Some(lower_date) = lower_key.release_date.as_deref().filter(|value| !value.is_empty())
    {
        query = query
            .filter(Column::ReleaseDate.gte(lower_date))
            .filter(Expr::col(Column::ReleaseDate).gt(lower_date).or(Expr::col(Column::Id).gt(lower_key.id)));
    }
    if let Some(upper_key) = upper
        && let Some(upper_date) = upper_key.release_date.as_deref().filter(|value| !value.is_empty())
    {
        query = query
            .filter(Column::ReleaseDate.lte(upper_date))
            .filter(Expr::col(Column::ReleaseDate).lt(upper_date).or(Expr::col(Column::Id).lt(upper_key.id)));
    }
    query
}

fn watched_range_with_partition_flag(
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> (Select<Entity>, bool) {
    let mut query = base_filtered(watchlist_id, normalized_query).filter(Column::IsWatched.eq(true));
    match mode {
        ItemOrderMode::Release => {
            let lower_date = lower.and_then(|key| key.release_date.as_deref()).filter(|date| !date.is_empty());
            let upper_date = upper.and_then(|key| key.release_date.as_deref()).filter(|date| !date.is_empty());
            match (lower, lower_date, upper, upper_date) {
                (Some(_), Some(_), Some(_), Some(_)) | (None, _, Some(_), Some(_)) => {
                    return (watched_dated_range_filter(watchlist_id, normalized_query, lower, upper), true);
                }
                _ => {}
            }
        }
        ItemOrderMode::Custom => {
            let lower_rank = lower.and_then(|key| key.custom_rank);
            let upper_rank = upper.and_then(|key| key.custom_rank);
            match (lower, lower_rank, upper, upper_rank) {
                (Some(lower_key), Some(lo_rank), Some(upper_key), Some(hi_rank)) => {
                    return (
                        query
                            .filter(Expr::col(Column::CustomRank).is_null().eq(false))
                            .filter(Column::CustomRank.gte(lo_rank))
                            .filter(Column::CustomRank.lte(hi_rank))
                            .filter(after_key(mode, lower_key))
                            .filter(before_key(mode, upper_key)),
                        true,
                    );
                }
                (None, _, Some(upper_key), Some(hi_rank)) => {
                    return (
                        query
                            .filter(Expr::col(Column::CustomRank).is_null().eq(false))
                            .filter(Column::CustomRank.lte(hi_rank))
                            .filter(before_key(mode, upper_key)),
                        true,
                    );
                }
                _ => {}
            }
        }
    }
    if let Some(lower_key) = lower {
        query = query.filter(after_key(mode, lower_key));
    }
    if let Some(upper_key) = upper {
        query = query.filter(before_key(mode, upper_key));
    }
    (query, false)
}

pub(crate) fn watched_range_filter(
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> Select<Entity> {
    watched_range_with_partition_flag(watchlist_id, mode, normalized_query, lower, upper).0
}

pub(crate) fn watched_range_ordered(
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
    direction: Order,
) -> Select<Entity> {
    let (query, partition_constrained) =
        watched_range_with_partition_flag(watchlist_id, mode, normalized_query, lower, upper);
    if partition_constrained {
        apply_partition_order(mode, query, direction)
    } else if matches!(direction, Order::Asc) {
        mode.apply_order(query)
    } else {
        apply_reverse_order(mode, query)
    }
}

pub(crate) async fn count_watched_in_range<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    mode: ItemOrderMode,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> Result<i64, DbErr> {
    if mode == ItemOrderMode::Release
        && upper.is_none()
        && lower.and_then(|key| key.release_date.as_deref()).is_some_and(|date| !date.is_empty())
    {
        let dated: i64 = watched_dated_range_filter(watchlist_id, normalized_query, lower, None)
            .select_only()
            .expr(Func::count(Expr::col(Column::Id)))
            .into_tuple::<i64>()
            .one(database)
            .await?
            .unwrap_or(0);
        let tba: i64 = base_filtered(watchlist_id, normalized_query)
            .filter(Column::IsWatched.eq(true))
            .filter(missing_date_expr().eq(1_i32))
            .select_only()
            .expr(Func::count(Expr::col(Column::Id)))
            .into_tuple::<i64>()
            .one(database)
            .await?
            .unwrap_or(0);
        return Ok(dated + tba);
    }
    watched_range_filter(watchlist_id, mode, normalized_query, lower, upper)
        .select_only()
        .expr(Func::count(Expr::col(Column::Id)))
        .into_tuple::<i64>()
        .one(database)
        .await
        .map(|value| value.unwrap_or(0))
}

pub(super) async fn count_distinct_years_skip_scan<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> Result<usize, DbErr> {
    let lower_is_tba = lower.is_some_and(|key| key.release_date.as_deref().is_none_or(str::is_empty));
    let mut distinct_years = if !lower_is_tba && normalized_query.is_empty() {
        count_distinct_dated_years_cte(database, watchlist_id, lower, upper).await?
    } else if !lower_is_tba {
        count_distinct_dated_years_loop(database, watchlist_id, normalized_query, lower, upper).await?
    } else {
        0_usize
    };
    let upper_allows_tba = upper.is_none_or(|key| key.release_date.as_deref().is_none_or(str::is_empty));
    if upper_allows_tba {
        let mut tba_query = base_filtered(watchlist_id, normalized_query)
            .filter(Column::IsWatched.eq(true))
            .filter(missing_date_expr().eq(1_i32));
        if lower_is_tba && let Some(lower_key) = lower {
            tba_query = tba_query.filter(after_key(ItemOrderMode::Release, lower_key));
        }
        if let Some(upper_key) = upper {
            tba_query = tba_query.filter(before_key(ItemOrderMode::Release, upper_key));
        }
        let has_tba: Option<i64> =
            tba_query.select_only().column(Column::Id).limit(1).into_tuple().one(database).await?;
        if has_tba.is_some() {
            distinct_years += 1;
        }
    }
    Ok(distinct_years.max(1))
}

async fn count_distinct_dated_years_cte<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> Result<usize, DbErr> {
    use sea_orm::{DbBackend, Statement, Value};
    let lower_dated =
        lower.and_then(|key| key.release_date.as_deref().filter(|value| !value.is_empty()).map(|date| (date, key.id)));
    let upper_dated =
        upper.and_then(|key| key.release_date.as_deref().filter(|value| !value.is_empty()).map(|date| (date, key.id)));
    let mut where_clause = String::from(
        "watchlist_id = ?1 AND is_watched = 1 \
         AND CASE WHEN release_date IS NULL OR release_date = '' THEN 1 ELSE 0 END = 0",
    );
    let mut values: Vec<Value> = vec![watchlist_id.into()];
    if let Some((lower_date, lower_id)) = lower_dated {
        let date_param = values.len() + 1;
        let id_param = values.len() + 2;
        values.push(lower_date.to_owned().into());
        values.push(lower_id.into());
        where_clause.push_str(&format!(
            " AND release_date >= ?{date_param} AND (release_date > ?{date_param} OR id > ?{id_param})"
        ));
    }
    if let Some((upper_date, upper_id)) = upper_dated {
        let date_param = values.len() + 1;
        let id_param = values.len() + 2;
        values.push(upper_date.to_owned().into());
        values.push(upper_id.into());
        where_clause.push_str(&format!(
            " AND release_date <= ?{date_param} AND (release_date < ?{date_param} OR id < ?{id_param})"
        ));
    }
    // ASCII '.' (46) immediately follows '-' (45), skipping both "{year}" and "{year}-*" in one B-tree seek.
    let sql = format!(
        "WITH RECURSIVE years(d) AS (\
            SELECT (SELECT release_date FROM watchlist_items WHERE {where_clause} ORDER BY release_date ASC, id ASC LIMIT 1)\
            UNION ALL \
            SELECT (SELECT release_date FROM watchlist_items WHERE {where_clause} \
                AND release_date >= (CASE WHEN instr(years.d, '-') > 0 THEN substr(years.d, 1, instr(years.d, '-') - 1) ELSE years.d END) || '.' \
                AND release_date > years.d \
                ORDER BY release_date ASC, id ASC LIMIT 1) \
            FROM years WHERE years.d IS NOT NULL\
        ) SELECT COUNT(*) FROM years WHERE d IS NOT NULL"
    );
    let statement = Statement::from_sql_and_values(DbBackend::Sqlite, sql, values);
    let row = database.query_one_raw(statement).await?;
    Ok(row.and_then(|record| record.try_get_by_index::<i64>(0).ok()).unwrap_or(0) as usize)
}

async fn count_distinct_dated_years_loop<C: ConnectionTrait>(
    database: &C,
    watchlist_id: i64,
    normalized_query: &str,
    lower: Option<&SortKey>,
    upper: Option<&SortKey>,
) -> Result<usize, DbErr> {
    let mut distinct_years = 0_usize;
    let mut min_date_inclusive: Option<String> = None;
    let mut min_date_exclusive: Option<String> = None;
    let mut last_year = String::new();
    loop {
        let mut query = apply_partition_order(
            ItemOrderMode::Release,
            watched_dated_range_filter(watchlist_id, normalized_query, lower, upper),
            Order::Asc,
        );
        if let Some(ref floor) = min_date_inclusive {
            query = query.filter(Column::ReleaseDate.gte(floor.as_str()));
        }
        if let Some(ref floor) = min_date_exclusive {
            query = query.filter(Column::ReleaseDate.gt(floor.as_str()));
        }
        let next_date: Option<Option<String>> =
            query.select_only().column(Column::ReleaseDate).limit(1).into_tuple().one(database).await?;
        let Some(Some(date)) = next_date else {
            break;
        };
        let year = display_year_str(&date);
        if year != last_year {
            distinct_years += 1;
            last_year = year.to_owned();
            min_date_inclusive = Some(format!("{year}."));
            min_date_exclusive = None;
        } else {
            min_date_inclusive = None;
            min_date_exclusive = Some(date);
        }
    }
    Ok(distinct_years)
}
