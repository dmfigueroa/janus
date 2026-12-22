#![cfg_attr(not(test), warn(clippy::unwrap_used))]

mod assets;
mod database;
mod features;
pub mod http;
pub mod integrations;
mod seed;
mod seed_wrapped;
mod sync;

use assets::with_legacy_v2_redirects;
pub use assets::{
    EmbeddedAsset, MANIFEST_PATH, PWA_VERSION, RENDER_VERSION, SERVICE_WORKER_PATH, asset_url, static_assets,
};
use axum::{
    Router,
    extract::FromRef,
    http::StatusCode,
    routing::{get, post},
};
pub use database::{
    entities::{authors::Authors, lineup_kind::LineupKind, lineups::Model as LineupModel},
    open_database, open_in_memory_database,
};
use integrations::{Providers, tmdb::TmdbCatalog};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
pub use seed::{SeedOutcome, SeededWatchlist, seed_preview};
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
    let config = StreamableHttpServerConfig::default().with_json_response(true).disable_allowed_hosts();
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
                    (StatusCode::SERVICE_UNAVAILABLE, "Database compatibility has not been validated")
                }
            }),
        )
        .route("/static/{*path}", get(assets::serve))
        .route(MANIFEST_PATH, get(assets::manifest))
        .route(SERVICE_WORKER_PATH, get(assets::service_worker))
        .fallback(|| async { (StatusCode::NOT_FOUND, "Page not found") });
    if ready { router } else { router.route("/", get(features::smoke::page)) }
}

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) lists: features::watchlists::Watchlists,
    pub(crate) providers: Providers,
    pub(crate) sync: sync::InvalidationHub,
    pub(crate) wrapped_cache: features::wrapped::WrappedCache,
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

impl FromRef<AppState> for features::wrapped::WrappedCache {
    fn from_ref(state: &AppState) -> Self {
        state.wrapped_cache.clone()
    }
}

pub fn database_router(database: sea_orm::DatabaseConnection) -> Router {
    database_router_with_providers(database, Providers::from_env())
}

pub fn database_router_with(database: sea_orm::DatabaseConnection, catalog: Arc<dyn TmdbCatalog>) -> Router {
    database_router_with_providers(database, Providers::tmdb_only(catalog))
}

pub fn database_router_with_providers(database: sea_orm::DatabaseConnection, providers: Providers) -> Router {
    use features::lineups::web as lw;
    use features::search::web as sw;
    use features::watchlists::{item_web, lifecycle_http as lh, merge_web, web as ww};
    use features::wrapped::web as wrw;
    let state = AppState {
        lists: features::watchlists::Watchlists(database),
        providers,
        sync: sync::InvalidationHub::new(),
        wrapped_cache: features::wrapped::WrappedCache::new(),
    };
    let rotations = Router::new()
        .route("/", get(lw::manage_lineups_page).post(lw::create_lineup_submit))
        .route("/new", get(lw::new_lineup_form))
        .route("/editor-watchlists", get(lw::editor_watchlists))
        .route("/enable", post(lw::enable_lineup_submit))
        .route("/move", post(lw::move_lineup_submit))
        .route("/reorder", post(lw::reorder_lineups_submit))
        .route("/custom/{id}", get(lw::custom_lineup_page).post(lw::edit_lineup_submit))
        .route("/custom/{id}/edit", get(lw::edit_lineup_form))
        .route("/custom/{id}/delete", get(lw::delete_lineup_form).post(lw::delete_lineup_submit));
    let watchlists = Router::new()
        .route("/", get(ww::list).post(ww::create))
        .route("/poster-preview", get(ww::poster_preview))
        .route("/sections/{section}", get(ww::section_cards))
        .route("/merge", get(merge_web::merge_form).post(merge_web::merge_submit))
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
            get(item_web::remove_form::<false>).post(item_web::remove_submit::<false>),
        )
        .route(
            "/{id}/items/{item_id}/remove-parent",
            get(item_web::remove_form::<true>).post(item_web::remove_submit::<true>),
        )
        .route("/{id}/items/{item_id}/move", get(item_web::move_form::<false>).post(item_web::move_submit::<false>))
        .route(
            "/{id}/items/{item_id}/move-parent",
            get(item_web::move_form::<true>).post(item_web::move_submit::<true>),
        )
        .route("/{id}/pause", post(lh::handle::<{ lh::PAUSE }>))
        .route("/{id}/resume", post(lh::handle::<{ lh::RESUME }>))
        .route("/{id}/skip", post(lh::handle::<{ lh::SKIP }>))
        .route("/{id}/delete", get(ww::delete_watchlist_form).post(ww::delete_watchlist_submit))
        .route("/{id}/rotate", post(lh::handle::<{ lh::ROTATE }>))
        .route("/{id}/undo", post(lh::handle::<{ lh::UNDO }>));
    let search = Router::new()
        .route("/", get(sw::search))
        .route("/detail", get(sw::detail))
        .route("/watchlists", get(sw::watchlists))
        .route("/custom", get(sw::custom_form).post(sw::submit_custom_item))
        .route("/add", post(sw::add));
    let wrapped = Router::new()
        .route("/", get(wrw::index))
        .route("/{year}", get(wrw::year_page))
        .route("/{year}/freeze", post(wrw::freeze_year));
    let mcp_state = state.clone();
    with_legacy_v2_redirects(
        Router::new()
            .route("/", get(lw::watch_now_page))
            .nest("/rotations", rotations)
            .nest("/watchlists", watchlists)
            .nest("/search", search)
            .nest("/wrapped", wrapped)
            .route("/sync", get(sync::events))
            .layer(axum::middleware::from_fn_with_state(state.sync.clone(), sync::publish_mutations))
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
    .layer(axum::middleware::from_fn(features::watchlists::mcp::compatibility))
    .layer(axum::middleware::from_fn(http::revalidate_html))
    .layer(http::compression_layer())
}

pub use features::lineups::{self, *};
pub use features::search;
pub use features::watchlists::discovery::*;
pub use features::watchlists::mcp::{self, legacy_json_response};
pub use features::watchlists::merge::*;
pub use features::watchlists::{self as watchlists_api, *};
pub use features::wrapped;
