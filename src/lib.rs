#![cfg_attr(not(test), warn(clippy::unwrap_used))]

mod assets;
mod database;
mod features;
pub mod http;
pub mod integrations;
mod pwa;
mod redirects;
mod seed;
mod sync;

pub use assets::{EmbeddedAsset, RENDER_VERSION, asset_url, static_assets};
pub use database::{
    entities::{authors::Authors, lineup_kind::LineupKind, lineups::Model as LineupModel},
    open_database, open_in_memory_database,
};
pub use pwa::{MANIFEST_PATH, PWA_VERSION, SERVICE_WORKER_PATH};
pub use seed::{SeedOutcome, SeededWatchlist, seed_preview};

use axum::{
    Router,
    extract::FromRef,
    http::StatusCode,
    routing::{get, post},
};
use integrations::{Providers, tmdb::TmdbCatalog};
use redirects::with_legacy_v2_redirects;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
struct SetupMcp;
impl rmcp::ServerHandler for SetupMcp {}

fn mcp_service<S, F>(factory: F) -> StreamableHttpService<S, LocalSessionManager>
where
    S: rmcp::ServerHandler,
    F: Fn() -> Result<S, std::io::Error> + Send + Sync + 'static,
{
    let mut sessions = LocalSessionManager::default();
    sessions.session_config.keep_alive = Some(Duration::from_secs(15 * 60));
    // Reverse proxy / Cloudflare Access owns host routing; rmcp's loopback allowlist rejects public hosts.
    let config = StreamableHttpServerConfig::default()
        .with_json_response(true)
        .disable_allowed_hosts();
    StreamableHttpService::new(factory, Arc::new(sessions), config)
}

pub fn router() -> Router {
    with_legacy_v2_redirects(base_router(false).nest_service("/mcp", mcp_service(|| Ok(SetupMcp))))
        .layer(axum::middleware::from_fn(http::revalidate_html))
        .layer(http::compression_layer())
}

fn base_router(ready: bool) -> Router {
    let router = Router::new()
        .route("/health/live", get(|| async { "live" }))
        .route(
            "/health/ready",
            get(move || async move {
                if ready {
                    (StatusCode::OK, "Database compatibility validated")
                } else {
                    (
                        StatusCode::SERVICE_UNAVAILABLE,
                        "Database compatibility has not been validated",
                    )
                }
            }),
        )
        .route("/static/{*path}", get(assets::serve))
        .route(pwa::MANIFEST_PATH, get(pwa::manifest))
        .route(pwa::SERVICE_WORKER_PATH, get(pwa::service_worker))
        .fallback(|| async { (StatusCode::NOT_FOUND, "Page not found") });
    if ready {
        router
    } else {
        router.route("/", get(features::smoke::page))
    }
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) lists: features::watchlists::Watchlists,
    pub(crate) providers: Providers,
    pub(crate) sync: sync::InvalidationHub,
}

impl FromRef<AppState> for features::watchlists::Watchlists {
    fn from_ref(state: &AppState) -> Self {
        state.lists.clone()
    }
}

impl FromRef<AppState> for sync::InvalidationHub {
    fn from_ref(state: &AppState) -> Self {
        state.sync.clone()
    }
}

pub fn database_router(database: sea_orm::DatabaseConnection) -> Router {
    database_router_with_providers(database, Providers::from_env())
}

pub fn database_router_with(
    database: sea_orm::DatabaseConnection,
    catalog: Arc<dyn TmdbCatalog>,
) -> Router {
    database_router_with_providers(database, Providers::tmdb_only(catalog))
}

pub fn database_router_with_providers(
    database: sea_orm::DatabaseConnection,
    providers: Providers,
) -> Router {
    use features::lineups::web as lw;
    use features::search::web as sw;
    use features::watchlists::{
        delete_web, lifecycle_http as lh, merge_web, move_web, remove_web, web as ww,
    };
    let state = AppState {
        lists: features::watchlists::Watchlists(database),
        providers,
        sync: sync::InvalidationHub::new(),
    };
    let rotations = Router::new()
        .route(
            "/",
            get(lw::manage_lineups_page).post(lw::create_lineup_submit),
        )
        .route("/new", get(lw::new_lineup_form))
        .route("/editor-watchlists", get(lw::editor_watchlists))
        .route("/enable", post(lw::enable_lineup_submit))
        .route("/move", post(lw::move_lineup_submit))
        .route("/reorder", post(lw::reorder_lineups_submit))
        .route(
            "/custom/{id}",
            get(lw::custom_lineup_page).post(lw::edit_lineup_submit),
        )
        .route("/custom/{id}/edit", get(lw::edit_lineup_form))
        .route(
            "/custom/{id}/delete",
            get(lw::delete_lineup_form).post(lw::delete_lineup_submit),
        );
    let watchlists = Router::new()
        .route("/", get(ww::list).post(ww::create))
        .route("/poster-preview", get(ww::poster_preview))
        .route("/sections/{section}", get(ww::section_cards))
        .route(
            "/merge",
            get(merge_web::merge_form).post(merge_web::merge_submit),
        )
        .route("/{id}", get(ww::detail).post(ww::update))
        .route("/{id}/view", post(ww::set_view))
        .route("/{id}/focus/{item_id}", get(ww::select_focus))
        .route("/{id}/menu", get(ww::card_menu))
        .route("/{id}/watched-run", get(ww::watched_run))
        .route("/{id}/reorder", post(ww::reorder))
        .route("/{id}/items/{item_id}/details", get(ww::item_details))
        .route("/{id}/items/{item_id}/menu", get(ww::item_menu))
        .route("/{id}/items/{item_id}/edit", get(ww::edit_item_form))
        .route("/{id}/items/{item_id}", post(ww::edit_item))
        .route("/{id}/items/{item_id}/watched", post(ww::set_item_watched))
        .route(
            "/{id}/items/{item_id}/remove",
            get(remove_web::remove_item_form).post(remove_web::remove_item_submit),
        )
        .route(
            "/{id}/items/{item_id}/remove-parent",
            get(remove_web::remove_parent_form).post(remove_web::remove_parent_submit),
        )
        .route(
            "/{id}/items/{item_id}/move",
            get(move_web::form::<false>).post(move_web::submit::<false>),
        )
        .route(
            "/{id}/items/{item_id}/move-parent",
            get(move_web::form::<true>).post(move_web::submit::<true>),
        )
        .route("/{id}/pause", post(lh::pause))
        .route("/{id}/resume", post(lh::resume))
        .route("/{id}/skip", post(lh::skip))
        .route(
            "/{id}/delete",
            get(delete_web::delete_watchlist_form).post(delete_web::delete_watchlist_submit),
        )
        .route("/{id}/rotate", post(lh::rotate))
        .route("/{id}/undo", post(lh::undo));
    let search = Router::new()
        .route("/", get(sw::search))
        .route("/detail", get(sw::detail))
        .route("/watchlists", get(sw::watchlists))
        .route("/custom", get(sw::custom_form).post(sw::submit_custom_item))
        .route("/add", post(sw::add));
    let mcp_state = state.clone();
    with_legacy_v2_redirects(
        Router::new()
            .route("/", get(lw::watch_now_page))
            .nest("/rotations", rotations)
            .nest("/watchlists", watchlists)
            .nest("/search", search)
            .route("/sync", get(sync::events))
            .layer(axum::middleware::from_fn_with_state(
                state.sync.clone(),
                sync::publish_mutations,
            ))
            .with_state(state)
            .merge(base_router(true))
            .nest_service(
                "/mcp",
                mcp_service(move || {
                    Ok(features::watchlists::mcp::WatchlistMcp::new(
                        mcp_state.lists.clone(),
                        mcp_state.providers.clone(),
                        mcp_state.sync.clone(),
                    ))
                }),
            ),
    )
    .layer(axum::middleware::from_fn(
        features::watchlists::mcp::compatibility,
    ))
    .layer(axum::middleware::from_fn(http::revalidate_html))
    .layer(http::compression_layer())
}

pub use features::lineups::{
    self, CustomLineup, Lineup, LineupChanges, LineupErrorField, LineupManagementData,
    LineupOverview, LineupReference, LineupRejection, LineupRejectionCode, SaveCustomLineup,
    SystemLineup, SystemLineupKey, create_custom_lineup, delete_lineup, read_lineup,
    read_lineup_management, read_lineup_overviews, read_lineups, reorder_lineups,
    save_custom_lineup, set_lineup_watchlists, update_lineup,
};
pub use features::search;
pub use features::watchlists::mcp::{self, legacy_json_response};
pub use features::watchlists::merge::{
    MergeInput, MergeInputTarget, MergeOutcome, MergeRejection, MergeRejectionCode, MergeRequest,
    MergeTarget,
};
pub use features::watchlists::{
    CardAction, CardReceipt, DeleteOutcome, EpisodeLabel, FieldPatch, ItemAuthors,
    ItemFieldUpdates, ItemMetadataError, ItemOrderMode, ItemTitle, LifecycleOutcome, MediaType,
    ParentRemovalPreview, ParentTitle, PosterPath, ReleaseDate, RemovalLabels, RemovalResult,
    RotateCard, RotateOutcome, RotatedCard, RuntimeMinutes, SeasonNumber, SetWatched,
    SetWatchedOutcome, SkipOutcome, SummarySelection, TimelineFilters, TimelineMode, TimelineView,
    UndoOutcome, VoteAverage, WatchlistDetail, WatchlistItem, WatchlistItemChanges,
    WatchlistLifecycle, WatchlistRecord, WatchlistStats, WatchlistSummary, Watchlists, addition,
    browse, build_stats, dialog,
    discovery::{
        DiscoveryError, DiscoveryOperation, ExactSelector, FindDiscoveryRequest, FindQuery,
        GetDiscoveryRequest, GetQuery, GroupedTitle, ItemPage, ItemQuery, ItemResults,
        ProviderIdentity, SummaryDiscoveryRequest, SummaryPage,
    },
    format_vote_average, item_dialog, progress, stats_from_items,
};
