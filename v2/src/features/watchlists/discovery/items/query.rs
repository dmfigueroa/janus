use super::super::{DiscoveryError, Page, invalid, positive_id, trimmed_text};
use crate::features::watchlists::MediaType;

/// Get-watchlist arguments after adapter-owned transport normalization.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GetDiscoveryRequest {
    pub watchlist_id: Option<i64>,
    pub page_size: Option<i64>,
    pub cursor: Option<String>,
    pub result_view: Option<String>,
}

/// Find-items arguments after adapter-owned transport normalization.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindDiscoveryRequest {
    pub watchlist_id: Option<i64>,
    pub watchlist_item_id: Option<i64>,
    pub provider: Option<String>,
    pub provider_id: Option<String>,
    pub media_type: Option<String>,
    pub query: Option<String>,
    pub page_size: Option<i64>,
    pub cursor: Option<String>,
    pub result_view: Option<String>,
}

/// A validated item request, after transport-level normalization.
pub enum ItemQuery {
    Get(GetQuery),
    Find(FindQuery),
}

/// A whole-watchlist read. Every item participates and the page window applies.
pub struct GetQuery {
    pub watchlist_id: i64,
    pub(super) view: ResultView,
    pub(super) page: Page,
}

/// A selector read. Exact selectors return every match without a page window;
/// text selectors filter and paginate.
pub enum FindQuery {
    Exact {
        selector: ExactSelector,
        watchlist_id: i64,
        view: ResultView,
    },
    Text {
        query: String,
        watchlist_id: i64,
        view: ResultView,
        page: Page,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExactSelector {
    Id(i64),
    Provider(ProviderIdentity),
}

/// The three fields that together identify an item's provider entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderIdentity {
    pub provider: String,
    pub provider_id: String,
    pub media_type: MediaType,
}

impl ProviderIdentity {
    /// Returns `None` only when no provider field is present. A partial
    /// selection is invalid, so the incomplete case never reaches selection.
    fn parse(
        provider: Option<String>,
        provider_id: Option<String>,
        media_type: Option<MediaType>,
    ) -> Result<Option<Self>, DiscoveryError> {
        match (provider, provider_id, media_type) {
            (None, None, None) => Ok(None),
            (Some(provider), Some(provider_id), Some(media_type)) => Ok(Some(Self {
                provider,
                provider_id,
                media_type,
            })),
            _ => Err(invalid("Provide one valid watchlist item selector.")),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResultView {
    Items,
    Titles,
}

impl ResultView {
    fn parse(value: Option<&str>) -> Result<Self, DiscoveryError> {
        match value.unwrap_or("items") {
            "items" => Ok(Self::Items),
            "titles" => Ok(Self::Titles),
            _ => Err(invalid("Invalid resultView.")),
        }
    }
}

impl ItemQuery {
    pub fn validate_get(request: GetDiscoveryRequest) -> Result<Self, DiscoveryError> {
        Ok(Self::Get(GetQuery::validate(request)?))
    }

    pub fn validate_find(request: FindDiscoveryRequest) -> Result<Self, DiscoveryError> {
        Ok(Self::Find(FindQuery::validate(request)?))
    }
}

impl GetQuery {
    fn validate(request: GetDiscoveryRequest) -> Result<Self, DiscoveryError> {
        Ok(Self {
            view: ResultView::parse(request.result_view.as_deref())?,
            watchlist_id: required_watchlist_id(request.watchlist_id)?,
            page: Page::new(request.page_size, request.cursor)?,
        })
    }
}

impl FindQuery {
    fn validate(request: FindDiscoveryRequest) -> Result<Self, DiscoveryError> {
        let view = ResultView::parse(request.result_view.as_deref())?;
        let media_type = validated_media_type(request.media_type)?;
        let query = trimmed_text(request.query, "query")?;
        let provider = trimmed_text(request.provider, "provider")?;
        let provider_id = trimmed_text(request.provider_id, "providerId")?;
        let item_id = positive_id(request.watchlist_item_id, "watchlistItemId")?;
        let watchlist_id = required_watchlist_id(request.watchlist_id)?;
        let provider_identity = ProviderIdentity::parse(provider, provider_id, media_type)?;
        let page_requested = request.page_size.is_some() || request.cursor.is_some();
        match (item_id, provider_identity, query, page_requested) {
            (Some(item_id), None, None, false) => Ok(Self::Exact {
                watchlist_id,
                selector: ExactSelector::Id(item_id),
                view,
            }),
            (None, Some(provider), None, false) => Ok(Self::Exact {
                watchlist_id,
                selector: ExactSelector::Provider(provider),
                view,
            }),
            (None, None, Some(query), _) => Ok(Self::Text {
                watchlist_id,
                query,
                view,
                page: Page::new(request.page_size, request.cursor)?,
            }),
            _ => Err(invalid("Provide one valid watchlist item selector.")),
        }
    }
}

fn validated_media_type(media_type: Option<String>) -> Result<Option<MediaType>, DiscoveryError> {
    match media_type {
        None => Ok(None),
        Some(media_type) => MediaType::parse(&media_type)
            .map(Some)
            .ok_or_else(|| invalid("Invalid mediaType.")),
    }
}

fn required_watchlist_id(watchlist_id: Option<i64>) -> Result<i64, DiscoveryError> {
    positive_id(watchlist_id, "watchlistId")?.ok_or_else(|| invalid("Invalid watchlist ID."))
}
