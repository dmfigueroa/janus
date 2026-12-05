mod assets;
mod database;
pub mod integrations;
mod pwa;
pub use assets::{EmbeddedAsset, asset_url, static_assets};
pub use database::open_database;
pub use pwa::{MANIFEST_PATH, PWA_VERSION, SERVICE_WORKER_PATH};
mod features;
pub mod http;

use axum::{Router, extract::FromRef, http::StatusCode, routing::get};
use integrations::Providers;
use integrations::tmdb::TmdbCatalog;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use std::sync::Arc;

#[derive(Clone)]
struct SetupMcp;
impl rmcp::ServerHandler for SetupMcp {}

pub fn router() -> Router {
    base_router(false)
        .nest_service(
            "/v2/mcp",
            StreamableHttpService::new(
                || Ok(SetupMcp),
                sessions(),
                StreamableHttpServerConfig::default().with_json_response(true),
            ),
        )
        .layer(axum::middleware::from_fn(http::revalidate_html))
}

fn base_router(database_ready: bool) -> Router {
    let router = Router::new()
        .route("/v2/health/live", get(|| async { "live" }))
        .route(
            "/v2/health/ready",
            get(move || async move {
                if database_ready {
                    (StatusCode::OK, "Database compatibility validated")
                } else {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Database compatibility has not been validated",
                    )
                }
            }),
        )
        .route("/v2/static/{*path}", get(assets::serve))
        .route(pwa::MANIFEST_PATH, get(pwa::manifest))
        .route(pwa::SERVICE_WORKER_PATH, get(pwa::service_worker))
        .fallback(|| async { (StatusCode::NOT_FOUND, "Page not found") });
    if database_ready {
        router
    } else {
        router
            .route("/v2", get(features::smoke::page))
            .route("/v2/", get(features::smoke::page))
    }
}

/// Router state. Watchlist handlers keep using [`Watchlists`] through [`FromRef`].
#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) lists: features::watchlists::Watchlists,
    pub(crate) providers: Providers,
}

impl FromRef<AppState> for features::watchlists::Watchlists {
    fn from_ref(state: &AppState) -> Self {
        state.lists.clone()
    }
}

/// Construct the feature router only after the existing database passes validation.
pub fn database_router(database: sea_orm::DatabaseConnection) -> Router {
    database_router_with_providers(database, Providers::from_env())
}

/// Same router as [`database_router`] with a caller-supplied TMDB catalog.
pub fn database_router_with(
    database: sea_orm::DatabaseConnection,
    catalog: Arc<dyn TmdbCatalog>,
) -> Router {
    database_router_with_providers(database, Providers::tmdb_only(catalog))
}

/// Same router as [`database_router`] with caller-supplied provider clients.
pub fn database_router_with_providers(
    database: sea_orm::DatabaseConnection,
    providers: Providers,
) -> Router {
    let state = AppState {
        lists: features::watchlists::Watchlists(database),
        providers,
    };
    Router::new()
        .route("/v2", get(features::lineups::web::watch_now_page))
        .route("/v2/", get(features::lineups::web::watch_now_page))
        .route(
            "/v2/rotations",
            get(features::lineups::web::manage_lineups_page)
                .post(features::lineups::web::create_lineup_submit),
        )
        .route(
            "/v2/rotations/new",
            get(features::lineups::web::new_lineup_form),
        )
        .route(
            "/v2/rotations/enable",
            axum::routing::post(features::lineups::web::enable_lineup_submit),
        )
        .route(
            "/v2/rotations/reorder",
            axum::routing::post(features::lineups::web::reorder_lineups_submit),
        )
        .route(
            "/v2/rotations/custom/{id}",
            get(features::lineups::web::custom_lineup_page)
                .post(features::lineups::web::edit_lineup_submit),
        )
        .route(
            "/v2/rotations/custom/{id}/edit",
            get(features::lineups::web::edit_lineup_form),
        )
        .route(
            "/v2/rotations/custom/{id}/delete",
            get(features::lineups::web::delete_lineup_form)
                .post(features::lineups::web::delete_lineup_submit),
        )
        .route(
            "/v2/watchlists",
            get(features::watchlists::web::list).post(features::watchlists::web::create),
        )
        .route(
            "/v2/watchlists/merge",
            get(features::watchlists::merge_web::merge_form)
                .post(features::watchlists::merge_web::merge_submit),
        )
        .route(
            "/v2/watchlists/{id}",
            get(features::watchlists::web::detail).post(features::watchlists::web::update),
        )
        .route(
            "/v2/watchlists/{id}/reorder",
            axum::routing::post(features::watchlists::web::reorder),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}/edit",
            get(features::watchlists::web::edit_item_form),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}",
            axum::routing::post(features::watchlists::web::edit_item),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}/watched",
            axum::routing::post(features::watchlists::web::set_item_watched),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}/remove",
            get(features::watchlists::remove_web::remove_item_form)
                .post(features::watchlists::remove_web::remove_item_submit),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}/remove-parent",
            get(features::watchlists::remove_web::remove_parent_form)
                .post(features::watchlists::remove_web::remove_parent_submit),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}/move",
            get(features::watchlists::move_web::form::<false>)
                .post(features::watchlists::move_web::submit::<false>),
        )
        .route(
            "/v2/watchlists/{id}/items/{item_id}/move-parent",
            get(features::watchlists::move_web::form::<true>)
                .post(features::watchlists::move_web::submit::<true>),
        )
        .route(
            "/v2/watchlists/{id}/pause",
            axum::routing::post(features::watchlists::lifecycle_http::pause),
        )
        .route(
            "/v2/watchlists/{id}/resume",
            axum::routing::post(features::watchlists::lifecycle_http::resume),
        )
        .route(
            "/v2/watchlists/{id}/skip",
            axum::routing::post(features::watchlists::lifecycle_http::skip),
        )
        .route(
            "/v2/watchlists/{id}/delete",
            get(features::watchlists::delete_web::delete_watchlist_form)
                .post(features::watchlists::delete_web::delete_watchlist_submit),
        )
        .route(
            "/v2/watchlists/{id}/rotate",
            axum::routing::post(features::watchlists::lifecycle_http::rotate),
        )
        .route(
            "/v2/watchlists/{id}/undo",
            axum::routing::post(features::watchlists::lifecycle_http::undo),
        )
        .route("/v2/search", get(features::search::web::search))
        .route("/v2/search/detail", get(features::search::web::detail))
        .route(
            "/v2/search/custom",
            axum::routing::post(features::search::web::prepare_custom_item),
        )
        .route(
            "/v2/search/add",
            axum::routing::post(features::search::web::add),
        )
        .with_state(state.clone())
        .merge(base_router(true))
        .nest_service(
            "/v2/mcp",
            StreamableHttpService::new(
                move || {
                    Ok(features::watchlists::mcp::WatchlistMcp::new(
                        state.lists.clone(),
                        state.providers.clone(),
                    ))
                },
                sessions(),
                StreamableHttpServerConfig::default().with_json_response(true),
            ),
        )
        .layer(axum::middleware::from_fn(
            features::watchlists::mcp::compatibility,
        ))
        .layer(axum::middleware::from_fn(http::revalidate_html))
}

fn sessions() -> Arc<LocalSessionManager> {
    let mut manager = LocalSessionManager::default();
    manager.session_config.keep_alive = Some(std::time::Duration::from_secs(15 * 60));
    Arc::new(manager)
}

pub use features::lineups;
pub use features::lineups::{
    CustomLineup, Lineup, LineupChanges, LineupErrorField, LineupIdentity, LineupManagementData,
    LineupReference, LineupRejection, LineupRejectionCode, SaveCustomLineup, SystemLineup,
    SystemLineupKey, create_custom_lineup, delete_lineup, read_lineup, read_lineup_management,
    read_lineups, reorder_lineups, save_custom_lineup, set_lineup_watchlists, update_lineup,
};
pub use features::search;
pub use features::watchlists::addition;
pub use features::watchlists::browse;
pub use features::watchlists::dialog;
pub use features::watchlists::item_dialog;
pub use features::watchlists::mcp;
pub use features::watchlists::mcp::legacy_json_response;
pub use features::watchlists::merge::{
    MergeInput, MergeInputTarget, MergeOutcome, MergeRejection, MergeRejectionCode, MergeRequest,
    MergeTarget,
};
pub use features::watchlists::{
    CardAction, CardReceipt, DeleteOutcome, FieldPatch, ItemMetadataError, ItemOrderMode,
    ItemTitle, LifecycleOutcome, MediaType, ParentRemovalPreview, PosterPath, ReleaseDate,
    RemovalLabels, RemovalResult, RotateCard, RotateOutcome, SetWatched, SetWatchedOutcome,
    SkipOutcome, SummarySelection, TimelineFilters, TimelineView, UndoCard, UndoOutcome,
    WatchlistDetail, WatchlistItem, WatchlistItemChanges, WatchlistLifecycle, WatchlistRecord,
    WatchlistStats, WatchlistSummary, Watchlists, build_stats,
    discovery::{
        DiscoveryError, DiscoveryOperation, ExactSelector, FindDiscoveryRequest, FindQuery,
        GetDiscoveryRequest, GetQuery, GroupedTitle, ItemPage, ItemQuery, ItemResults,
        ProviderIdentity, SummaryDiscoveryRequest, SummaryPage,
    },
    progress, stats_from_items,
};
