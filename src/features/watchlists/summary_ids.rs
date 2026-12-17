use sea_orm::{ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter};

use crate::database::entities::watchlists;

use super::snapshot::hydrate;
use super::summary::WatchlistSummary;

pub(crate) async fn summaries_by_ids<C: ConnectionTrait>(
    database: &C,
    ids: &[i64],
) -> Result<Vec<WatchlistSummary>, DbErr> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let headers = watchlists::Entity::find()
        .filter(watchlists::Column::Id.is_in(ids.iter().copied()))
        .all(database)
        .await?;
    hydrate(database, headers, ids).await
}
