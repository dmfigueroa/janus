//! Throwaway UI prototype: three structurally different variants of Watch Now,
//! switchable via `?variant=current|A|B|C` on the existing `/` route.
//!
//! Hidden in release builds (`cfg!(debug_assertions)`) so a stray merge cannot
//! ship the prototype switcher or throwaway layouts to production.

use super::super::view::WatchNowView;
use axum::http::HeaderMap;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum WatchNowVariant {
    #[default]
    Current,
    LineupTabs,
    SplitIndex,
    CompactAccordions,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WatchNowQuery {
    pub(crate) variant: Option<String>,
    pub(crate) lineup: Option<String>,
}

pub(crate) struct PrototypeSwitcherView {
    pub(crate) code: &'static str,
    pub(crate) label: &'static str,
    pub(crate) prev_href: &'static str,
    pub(crate) next_href: &'static str,
    pub(crate) query_value: &'static str,
}

pub(crate) struct WatchNowPrototypeState {
    pub(crate) variant: WatchNowVariant,
    pub(crate) active_lineup: String,
    pub(crate) has_selected_lineup: bool,
    pub(crate) switcher: Option<PrototypeSwitcherView>,
}

impl WatchNowVariant {
    pub(crate) fn from_query(raw: Option<&str>) -> Self {
        if !cfg!(debug_assertions) {
            return Self::Current;
        }
        match raw.map(str::trim) {
            Some(value) if value.eq_ignore_ascii_case("a") => Self::LineupTabs,
            Some(value) if value.eq_ignore_ascii_case("b") => Self::SplitIndex,
            Some(value) if value.eq_ignore_ascii_case("c") => Self::CompactAccordions,
            _ => Self::Current,
        }
    }

    pub(crate) fn from_headers(headers: &HeaderMap) -> Self {
        if !cfg!(debug_assertions) {
            return Self::Current;
        }
        let param = current_url_param(headers, "variant");
        Self::from_query(param.as_deref())
    }

    pub(crate) const fn query_value(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::LineupTabs => "A",
            Self::SplitIndex => "B",
            Self::CompactAccordions => "C",
        }
    }

    const fn switcher(self) -> PrototypeSwitcherView {
        match self {
            Self::Current => PrototypeSwitcherView {
                code: "Current",
                label: "Stacked lineups",
                prev_href: "/?variant=C",
                next_href: "/?variant=A",
                query_value: self.query_value(),
            },
            Self::LineupTabs => PrototypeSwitcherView {
                code: "A",
                label: "Lineup tabs",
                prev_href: "/?variant=current",
                next_href: "/?variant=B",
                query_value: self.query_value(),
            },
            Self::SplitIndex => PrototypeSwitcherView {
                code: "B",
                label: "Split index",
                prev_href: "/?variant=A",
                next_href: "/?variant=C",
                query_value: self.query_value(),
            },
            Self::CompactAccordions => PrototypeSwitcherView {
                code: "C",
                label: "Accordions",
                prev_href: "/?variant=B",
                next_href: "/?variant=current",
                query_value: self.query_value(),
            },
        }
    }
}

impl WatchNowPrototypeState {
    pub(crate) fn from_request(
        view: &WatchNowView,
        query: &WatchNowQuery,
        headers: &HeaderMap,
    ) -> Self {
        let variant = query
            .variant
            .as_deref()
            .map(|raw| WatchNowVariant::from_query(Some(raw)))
            .unwrap_or_else(|| WatchNowVariant::from_headers(headers));
        let requested_lineup = query
            .lineup
            .clone()
            .or_else(|| current_url_param(headers, "lineup"));
        Self::build(view, variant, requested_lineup.as_deref())
    }

    pub(crate) fn from_headers(view: &WatchNowView, headers: &HeaderMap) -> Self {
        let variant = WatchNowVariant::from_headers(headers);
        let requested_lineup = current_url_param(headers, "lineup");
        Self::build(view, variant, requested_lineup.as_deref())
    }

    fn build(
        view: &WatchNowView,
        variant: WatchNowVariant,
        requested_lineup: Option<&str>,
    ) -> Self {
        let (active_lineup, has_selected_lineup) = resolve_active_lineup(view, requested_lineup);
        let switcher = cfg!(debug_assertions).then(|| variant.switcher());
        Self {
            variant,
            active_lineup,
            has_selected_lineup,
            switcher,
        }
    }

    pub(crate) fn is_variant_a(&self) -> bool {
        self.variant == WatchNowVariant::LineupTabs
    }

    pub(crate) fn is_variant_b(&self) -> bool {
        self.variant == WatchNowVariant::SplitIndex
    }

    pub(crate) fn is_variant_c(&self) -> bool {
        self.variant == WatchNowVariant::CompactAccordions
    }

    pub(crate) fn is_active_lineup(&self, key: &str) -> bool {
        self.active_lineup == key
    }
}

fn resolve_active_lineup(view: &WatchNowView, requested: Option<&str>) -> (String, bool) {
    if let Some(target) = requested
        && view.lineups.iter().any(|lineup| lineup.key == target)
    {
        return (target.to_owned(), true);
    }
    let fallback = view
        .lineups
        .first()
        .map(|lineup| lineup.key.clone())
        .unwrap_or_default();
    (fallback, false)
}

fn current_url_param(headers: &HeaderMap, key: &str) -> Option<String> {
    let raw_url = headers.get("hx-current-url")?.to_str().ok()?;
    let query = raw_url.split_once('?')?.1.split('#').next()?;
    form_urlencoded::parse(query.as_bytes())
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.into_owned())
}
