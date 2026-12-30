use crate::harness::{base_url, open_client, set_viewport, wait_until};
use std::time::Duration;

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn reorder_custom_element_upgrades_guards_drag_and_releases_listeners() {
    let base = base_url().await;
    let client = open_client().await;
    set_viewport(&client, 1280, 900).await;

    client.goto(&format!("{base}/watchlists/41")).await.unwrap();
    wait_until(Duration::from_secs(10), "watchlist-reorder upgraded", || {
        let client = client.clone();
        async move {
            client
                .execute(
                    "const el = document.querySelector('watchlist-reorder'); return Boolean(el && customElements.get('watchlist-reorder') && el instanceof customElements.get('watchlist-reorder'));",
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    let signals = client
        .execute(
            r#"
            const timeline = document.querySelector('watchlist-reorder');
            const shadowRoot = timeline.shadowRoot;
            const beforePress = Boolean(window.Sortable && window.Sortable.get(timeline));
            timeline.querySelector('.reorder-handle')
              .dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }));
            const afterPress = Boolean(window.Sortable && window.Sortable.get(timeline));

            timeline.setDragging(true);
            const trigger = timeline.querySelector('[data-item-actions-trigger]');
            const actionClick = new MouseEvent('click', { bubbles: true, cancelable: true });
            trigger.dispatchEvent(actionClick);

            const ownSwap = new CustomEvent('htmx:beforeSwap', {
              cancelable: true,
              detail: { target: timeline },
            });
            document.dispatchEvent(ownSwap);

            const draggingAttr = timeline.hasAttribute('data-dragging');
            timeline.remove();
            const detachedSwap = new CustomEvent('htmx:beforeSwap', {
              cancelable: true,
              detail: { target: document.body },
            });
            document.dispatchEvent(detachedSwap);

            return {
              lightDom: shadowRoot === null,
              beforePress,
              afterPress,
              draggingAttr,
              actionTriggerBlocked: actionClick.defaultPrevented,
              ownSwapBlocked: ownSwap.defaultPrevented,
              detachedSwapBlocked: detachedSwap.defaultPrevented,
            };
            "#,
            vec![],
        )
        .await
        .unwrap();

    assert_eq!(signals["lightDom"].as_bool(), Some(true), "{signals}");
    assert_eq!(signals["beforePress"].as_bool(), Some(false), "{signals}");
    assert_eq!(signals["afterPress"].as_bool(), Some(true), "{signals}");
    assert_eq!(signals["draggingAttr"].as_bool(), Some(true), "{signals}");
    assert_eq!(signals["actionTriggerBlocked"].as_bool(), Some(true), "{signals}");
    assert_eq!(signals["ownSwapBlocked"].as_bool(), Some(true), "{signals}");
    assert_eq!(signals["detachedSwapBlocked"].as_bool(), Some(false), "{signals}");

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn search_sheet_swipe_touch_action_and_browse_infinite_scroll() {
    let base = base_url().await;
    let client = open_client().await;
    set_viewport(&client, 390, 844).await;

    // 1. Search detail sheet swipe surface & touch-action transitions.
    client.goto(&format!("{base}/search")).await.unwrap();
    let long_overview =
        "Long overview sentence for testing vertical scrolling inside the mobile search detail sheet. ".repeat(35);
    let sheet_states = client
        .execute_async(
            r#"
            const [overview, done] = arguments;
            const params = new URLSearchParams({
              provider: 'tmdb',
              providerId: '550',
              mediaType: 'movie',
              title: 'Touch Sheet Test',
              year: '1999',
              overview,
            });
            fetch('/search/detail?' + params.toString(), { headers: { 'hx-request': 'true' } })
              .then((res) => res.text())
              .then((html) => {
                const dialog = document.getElementById('search-dialog');
                dialog.innerHTML = html;
                dialog.showModal();
                requestAnimationFrame(() => requestAnimationFrame(() => {
                  const handle = dialog.querySelector('[data-sheet-swipe-handle]');
                  const atTop = {
                    open: dialog.open,
                    overflows: dialog.scrollHeight > dialog.clientHeight,
                    surface: dialog.dataset.swipeSurface,
                    handleTouchAction: getComputedStyle(handle).touchAction,
                    modalOverscrollY: getComputedStyle(document.documentElement).overscrollBehaviorY,
                  };
                  dialog.scrollTop = 120;
                  dialog.dispatchEvent(new Event('scroll'));
                  requestAnimationFrame(() => {
                    const scrolled = {
                      scrollTop: dialog.scrollTop,
                      surface: dialog.dataset.swipeSurface,
                      dialogTouchAction: getComputedStyle(dialog).touchAction,
                    };
                    dialog.close();
                    const closedOverscrollY = getComputedStyle(document.documentElement).overscrollBehaviorY;
                    done({ atTop, scrolled, closedOverscrollY });
                  });
                }));
              });
            "#,
            vec![serde_json::Value::String(long_overview)],
        )
        .await
        .unwrap();
    assert_eq!(sheet_states["atTop"]["open"].as_bool(), Some(true), "{sheet_states}");
    assert_eq!(sheet_states["atTop"]["overflows"].as_bool(), Some(true), "{sheet_states}");
    assert_eq!(sheet_states["atTop"]["surface"].as_str(), Some("top"), "{sheet_states}");
    assert_eq!(sheet_states["atTop"]["handleTouchAction"].as_str(), Some("none"), "{sheet_states}");
    assert_eq!(sheet_states["atTop"]["modalOverscrollY"].as_str(), Some("contain"), "{sheet_states}");
    assert!(sheet_states["scrolled"]["scrollTop"].as_f64().unwrap_or(0.0) > 0.0, "{sheet_states}");
    assert_eq!(sheet_states["scrolled"]["surface"].as_str(), Some("scrolled"), "{sheet_states}");
    assert_eq!(sheet_states["scrolled"]["dialogTouchAction"].as_str(), Some("pan-y"), "{sheet_states}");
    assert_eq!(sheet_states["closedOverscrollY"].as_str(), Some("auto"), "{sheet_states}");

    // 2. Browse infinite scroll appends cards past the initial 50-item page.
    client.goto(&format!("{base}/watchlists")).await.unwrap();
    let initial_cards = client
        .execute(
            "return document.querySelectorAll('#watchlist-grid .watchlist-card[data-watchlist-id]').length;",
            vec![],
        )
        .await
        .unwrap()
        .as_u64()
        .unwrap_or(0);
    assert_eq!(initial_cards, 50, "initial browse page should render 50 cards");

    client
        .execute("document.getElementById('browse-more')?.scrollIntoView({ behavior: 'instant' });", vec![])
        .await
        .unwrap();
    wait_until(Duration::from_secs(10), "browse infinite scroll appended", || {
        let client = client.clone();
        async move {
            client
                .execute(
                    "return document.querySelectorAll('#watchlist-grid .watchlist-card[data-watchlist-id]').length;",
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_u64())
                .unwrap_or(0)
                > 50
        }
    })
    .await;

    client.close().await.unwrap();
}
