use crate::harness::{open_client, set_viewport, spawn_isolated_server, wait_until};
use std::time::Duration;

async fn click_selector(client: &fantoccini::Client, selector: &str) {
    wait_until(Duration::from_secs(5), &format!("click {selector}"), || {
        let client = client.clone();
        let selector = selector.to_owned();
        async move {
            client
                .execute(
                    "const el = document.querySelector(arguments[0]); if (!el) return false; el.click(); return true;",
                    vec![serde_json::Value::String(selector)],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;
}

async fn has_no_stale_transition_names(client: &fantoccini::Client) -> bool {
    client
        .execute(
            r#"
            return [...document.querySelectorAll('*')].every((el) => {
              const staticChoice = el.matches('.watch-now-choice') && /^vt-choice-\d+$/.test(el.style.viewTransitionName);
              return (staticChoice || !el.style.viewTransitionName) && !el.style.viewTransitionClass;
            });
            "#,
            vec![],
        )
        .await
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

async fn wait_for_transitions_idle(client: &fantoccini::Client) {
    wait_until(Duration::from_secs(5), "view transitions idle and names cleaned up", || {
        let client = client.clone();
        async move {
            let idle = client
                .execute("return !document.activeViewTransition;", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false);
            idle && has_no_stale_transition_names(&client).await
        }
    })
    .await;
}

async fn wait_for_navigation(client: &fantoccini::Client, expected_path: &str, description: &str) {
    wait_until(Duration::from_secs(5), description, || {
        let client = client.clone();
        let expected_path = expected_path.to_owned();
        async move {
            if !client.current_url().await.is_ok_and(|url| url.path() == expected_path) {
                return false;
            }
            client
                .execute("return document.readyState === 'complete';", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;
    let _ = client
        .execute_async(
            "const done = arguments[0]; requestAnimationFrame(() => requestAnimationFrame(() => done(true)));",
            vec![],
        )
        .await;
    wait_for_transitions_idle(client).await;
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn watchlist_detail_opens_first_index_item_only_when_coming_from_thumbnail() {
    let base = spawn_isolated_server();
    let client = open_client().await;
    set_viewport(&client, 1280, 800).await;

    // 1. Direct visit leaves the pre-rendered Index accordion closed.
    client.goto(&format!("{base}/watchlists/41")).await.unwrap();
    wait_for_transitions_idle(&client).await;
    let direct_open = client
        .execute(
            r#"
            const details = document.querySelector('article[data-cover-row] details.index-accordion');
            return { exists: Boolean(details), open: Boolean(details?.open) };
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(direct_open["exists"].as_bool(), Some(true), "{direct_open}");
    assert_eq!(direct_open["open"].as_bool(), Some(false), "{direct_open}");

    // 2. Non-thumbnail link from /search?watchlist=41 leaves it closed.
    client.goto(&format!("{base}/search?watchlist=41")).await.unwrap();
    click_selector(&client, ".search-context-target a").await;
    wait_for_navigation(&client, "/watchlists/41", "navigated to watchlist 41 from search").await;
    let from_search_open = client
        .execute(
            "return Boolean(document.querySelector('article[data-cover-row] details.index-accordion')?.open);",
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(from_search_open.as_bool(), Some(false));

    // 3. Thumbnail card click from /watchlists opens the first Index item with inline details ready.
    client.goto(&format!("{base}/watchlists")).await.unwrap();
    click_selector(&client, r#".watchlist-card[data-watchlist-id="41"] .card-cover"#).await;
    wait_for_navigation(&client, "/watchlists/41", "navigated to watchlist 41 from card").await;
    let from_card = client
        .execute(
            r#"
            const details = document.querySelector('article[data-cover-row] details.index-accordion');
            const art = details?.querySelector('.timeline-art');
            const rect = art?.getBoundingClientRect();
            return {
              open: Boolean(details?.open),
              hasLoading: Boolean(details?.querySelector('.index-details-loading')),
              artVisible: Boolean(rect && rect.width > 0 && rect.height > 0),
            };
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(from_card["open"].as_bool(), Some(true), "{from_card}");
    assert_eq!(from_card["hasLoading"].as_bool(), Some(false), "{from_card}");
    assert_eq!(from_card["artVisible"].as_bool(), Some(true), "{from_card}");

    // 4. Reload leaves the accordion closed.
    client.refresh().await.unwrap();
    wait_for_navigation(&client, "/watchlists/41", "reloaded watchlist 41").await;
    let reload_open = client
        .execute(
            "return Boolean(document.querySelector('article[data-cover-row] details.index-accordion')?.open);",
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(reload_open.as_bool(), Some(false), "reload should leave first Index item closed");

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn watch_now_picker_stage_and_detail_view_toggle_transition_and_clean_up() {
    let base = spawn_isolated_server();
    let client = open_client().await;
    set_viewport(&client, 1280, 800).await;

    client.goto(&format!("{base}/")).await.unwrap();
    let has_picker = client
        .execute("return Boolean(document.querySelector('[data-watch-now-pick]'));", vec![])
        .await
        .unwrap()
        .as_bool()
        .unwrap_or(false);
    if has_picker {
        click_selector(&client, "[data-watch-now-pick]").await;
        wait_until(Duration::from_secs(5), "watch now stage loaded", || {
            let client = client.clone();
            async move {
                client
                    .execute("return Boolean(document.querySelector('[data-watch-now-stage]'));", vec![])
                    .await
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
            }
        })
        .await;
        wait_for_transitions_idle(&client).await;
        let focused_heading = client
            .execute("return Boolean(document.activeElement?.matches('#watch-now .lineup-heading'));", vec![])
            .await
            .unwrap();
        assert_eq!(focused_heading.as_bool(), Some(true), "focus should move to stage heading");
    }

    // Navigate from a Watch Now choice card into its watchlist detail page.
    let target_id = client
        .execute("return document.querySelector('.watch-now-choice')?.dataset.watchlistId || null;", vec![])
        .await
        .unwrap()
        .as_str()
        .map(str::to_owned);
    if let Some(id) = target_id {
        click_selector(&client, ".watch-now-choice-art").await;
        let expected_path = format!("/watchlists/{id}");
        wait_for_navigation(&client, &expected_path, "navigated to watchlist from Watch Now").await;
        let opened = client
            .execute(
                "return Boolean(document.querySelector('article[data-cover-row] details.index-accordion')?.open);",
                vec![],
            )
            .await
            .unwrap();
        assert_eq!(opened.as_bool(), Some(true), "Watch Now thumbnail click should open first Index item");

        // Toggle Index -> Reel -> Index via HTMX View Transitions.
        click_selector(&client, "#watchlist-view-reel").await;
        wait_until(Duration::from_secs(5), "switched to reel view", || {
            let client = client.clone();
            async move {
                client
                    .execute("return document.querySelector('.timeline')?.dataset.view === 'reel';", vec![])
                    .await
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
            }
        })
        .await;
        wait_for_transitions_idle(&client).await;

        click_selector(&client, "#watchlist-view-index").await;
        wait_until(Duration::from_secs(5), "switched back to index view", || {
            let client = client.clone();
            async move {
                client
                    .execute("return document.querySelector('.timeline')?.dataset.view === 'index';", vec![])
                    .await
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
            }
        })
        .await;
        wait_for_transitions_idle(&client).await;
        let reopened = client
            .execute(
                "return Boolean(document.querySelector('article[data-cover-row] details.index-accordion')?.open);",
                vec![],
            )
            .await
            .unwrap();
        assert_eq!(reopened.as_bool(), Some(true), "Reel -> Index transition should open target accordion");
    }

    // Return to Watch Now and back to picker if available.
    if has_picker {
        client.goto(&format!("{base}/")).await.unwrap();
        if client
            .execute("return Boolean(document.querySelector('[data-watch-now-pick]'));", vec![])
            .await
            .unwrap()
            .as_bool()
            .unwrap_or(false)
        {
            click_selector(&client, "[data-watch-now-pick]").await;
            wait_until(Duration::from_secs(5), "stage reloaded", || {
                let client = client.clone();
                async move {
                    client
                        .execute("return Boolean(document.querySelector('[data-watch-now-back]'));", vec![])
                        .await
                        .ok()
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false)
                }
            })
            .await;
            wait_for_transitions_idle(&client).await;
            click_selector(&client, "[data-watch-now-back]").await;
            wait_until(Duration::from_secs(5), "returned to picker", || {
                let client = client.clone();
                async move {
                    client
                        .execute("return Boolean(document.querySelector('[data-watch-now-pick]'));", vec![])
                        .await
                        .ok()
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false)
                }
            })
            .await;
            wait_for_transitions_idle(&client).await;
        }
    }

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn reduced_motion_navigation_and_toggle_skip_transitions_cleanly() {
    let base = spawn_isolated_server();
    let client = crate::harness::open_client_with_reduced_motion(true).await;
    set_viewport(&client, 1280, 800).await;

    client.goto(&format!("{base}/watchlists")).await.unwrap();
    let is_reduced =
        client.execute("return window.matchMedia('(prefers-reduced-motion: reduce)').matches;", vec![]).await.unwrap();
    assert_eq!(is_reduced.as_bool(), Some(true), "browser should emulate prefers-reduced-motion: reduce");

    click_selector(&client, r#".watchlist-card[data-watchlist-id="41"] .card-cover"#).await;
    wait_for_navigation(&client, "/watchlists/41", "navigated to watchlist 41").await;

    let open = client
        .execute(
            "return Boolean(document.querySelector('article[data-cover-row] details.index-accordion')?.open);",
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(open.as_bool(), Some(true));

    // Confirm HTMX view switch completes with zero activeViewTransition under reduced motion.
    click_selector(&client, "#watchlist-view-reel").await;
    wait_until(Duration::from_secs(5), "switched to reel view under reduced motion", || {
        let client = client.clone();
        async move {
            client
                .execute("return document.querySelector('.timeline')?.dataset.view === 'reel';", vec![])
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;
    wait_for_transitions_idle(&client).await;

    client.close().await.unwrap();
}

async fn install_pageswap_probe(client: &fantoccini::Client) {
    client
        .execute(
            r#"
            sessionStorage.removeItem('janus-vt-probe');
            window.addEventListener('pageswap', (event) => {
              const names = [];
              for (const el of document.querySelectorAll('[style*="view-transition-name"]')) {
                const name = el.style.viewTransitionName;
                if (name && name !== 'none') names.push(name);
              }
              const types = event.viewTransition ? [...event.viewTransition.types] : [];
              sessionStorage.setItem('janus-vt-probe', JSON.stringify({
                names,
                types,
                hasTransition: Boolean(event.viewTransition),
                from: location.pathname + location.search,
              }));
            });
            "#,
            vec![],
        )
        .await
        .unwrap();
}

async fn read_pageswap_probe(client: &fantoccini::Client) -> serde_json::Value {
    client
        .execute(
            r#"
            const raw = sessionStorage.getItem('janus-vt-probe');
            return raw ? JSON.parse(raw) : null;
            "#,
            vec![],
        )
        .await
        .unwrap()
}

async fn outgoing_storage_is_cleared(client: &fantoccini::Client) -> bool {
    client
        .execute("return sessionStorage.getItem('janus-vt-outgoing') === null;", vec![])
        .await
        .unwrap()
        .as_bool()
        .unwrap_or(false)
}

async fn visible_watchlist_ids(client: &fantoccini::Client, selector: &str) -> Vec<String> {
    let value = client
        .execute(
            r#"
            const ids = [];
            for (const el of document.querySelectorAll(arguments[0])) {
              const rect = el.getBoundingClientRect();
              if (
                rect.width > 0 &&
                rect.height > 0 &&
                rect.bottom > 0 &&
                rect.top < window.innerHeight &&
                rect.right > 0 &&
                rect.left < window.innerWidth &&
                el.dataset.watchlistId
              ) {
                ids.push(el.dataset.watchlistId);
              }
            }
            return [...new Set(ids)];
            "#,
            vec![serde_json::Value::String(selector.to_owned())],
        )
        .await
        .unwrap();
    value.as_array().into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)).collect()
}

fn probe_names_with_prefix(probe: &serde_json::Value, prefix: &str) -> Vec<String> {
    probe["names"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str())
        .filter(|name| name.starts_with(prefix))
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn bottom_bar_navigation_morphs_shared_elements_across_views() {
    let base = spawn_isolated_server();
    let client = open_client().await;
    set_viewport(&client, 1280, 800).await;

    // 1. /watchlists -> bottom bar "/" (Watch Now)
    client.goto(&format!("{base}/watchlists")).await.unwrap();
    wait_for_transitions_idle(&client).await;
    install_pageswap_probe(&client).await;
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "navigated to Watch Now from bottom bar").await;

    let to_watch_now = read_pageswap_probe(&client).await;
    let to_watch_now_arts = probe_names_with_prefix(&to_watch_now, "vt-wl-art-");
    assert!(to_watch_now["hasTransition"].as_bool() == Some(true), "{to_watch_now}");
    assert!(!to_watch_now_arts.is_empty(), "expected vt-wl-art-* on /watchlists -> /: {to_watch_now}");
    assert!(
        to_watch_now["types"].as_array().is_some_and(|types| types.iter().any(|item| item == "tab")),
        "expected tab transition type: {to_watch_now}"
    );
    assert!(outgoing_storage_is_cleared(&client).await, "janus-vt-outgoing should be consumed on /");
    let watch_now_ids =
        visible_watchlist_ids(&client, ".watch-now-thumb[data-watchlist-id], .watch-now-choice[data-watchlist-id]")
            .await;
    assert!(
        watch_now_ids.iter().any(|id| to_watch_now_arts.contains(&format!("vt-wl-art-{id}"))),
        "expected overlapping watchlist IDs on / ({watch_now_ids:?}) vs {to_watch_now_arts:?}"
    );

    // 2. "/" -> bottom bar "/watchlists" (My Lists)
    install_pageswap_probe(&client).await;
    click_selector(&client, r#"#primary-nav a[href="/watchlists"]"#).await;
    wait_for_navigation(&client, "/watchlists", "navigated to My Lists from bottom bar").await;

    let to_lists = read_pageswap_probe(&client).await;
    let to_lists_arts = probe_names_with_prefix(&to_lists, "vt-wl-art-");
    assert!(!to_lists_arts.is_empty(), "expected vt-wl-art-* on / -> /watchlists: {to_lists}");
    assert!(
        to_lists["types"].as_array().is_some_and(|types| types.iter().any(|item| item == "tab")),
        "expected tab transition type: {to_lists}"
    );
    assert!(outgoing_storage_is_cleared(&client).await, "janus-vt-outgoing should be consumed on /watchlists");
    let list_ids = visible_watchlist_ids(&client, ".watchlist-card[data-watchlist-id]").await;
    assert!(
        list_ids.iter().any(|id| to_lists_arts.contains(&format!("vt-wl-art-{id}"))),
        "expected overlapping watchlist IDs on /watchlists ({list_ids:?}) vs {to_lists_arts:?}"
    );

    // 3. Watch Now stage (/?lineup=...) -> bottom bar "/" (picker)
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "returned to Watch Now").await;
    let has_picker = client
        .execute("return Boolean(document.querySelector('[data-watch-now-pick]'));", vec![])
        .await
        .unwrap()
        .as_bool()
        .unwrap_or(false);
    if has_picker {
        click_selector(&client, "[data-watch-now-pick]").await;
        wait_until(Duration::from_secs(5), "watch now stage loaded", || {
            let client = client.clone();
            async move {
                client
                    .execute("return Boolean(document.querySelector('[data-watch-now-stage]'));", vec![])
                    .await
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
            }
        })
        .await;
        wait_for_transitions_idle(&client).await;
        install_pageswap_probe(&client).await;
        click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
        wait_for_navigation(&client, "/", "navigated from stage to picker via bottom bar").await;

        let stage_to_picker = read_pageswap_probe(&client).await;
        let stage_arts = probe_names_with_prefix(&stage_to_picker, "vt-wl-art-");
        assert!(!stage_arts.is_empty(), "expected vt-wl-art-* on stage -> picker: {stage_to_picker}");
        assert!(outgoing_storage_is_cleared(&client).await, "janus-vt-outgoing should be consumed on picker");
        let picker_ids = visible_watchlist_ids(&client, ".watch-now-thumb[data-watchlist-id]").await;
        assert!(
            picker_ids.iter().any(|id| stage_arts.contains(&format!("vt-wl-art-{id}"))),
            "expected overlapping thumbs on picker ({picker_ids:?}) vs {stage_arts:?}"
        );
    }

    // 4. /watchlists -> /watchlists/41 -> bottom bar "/"
    client.goto(&format!("{base}/watchlists")).await.unwrap();
    wait_for_transitions_idle(&client).await;
    click_selector(&client, r#".watchlist-card[data-watchlist-id="41"] .card-cover"#).await;
    wait_for_navigation(&client, "/watchlists/41", "navigated to watchlist 41").await;
    install_pageswap_probe(&client).await;
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "navigated from watchlist 41 to Watch Now via bottom bar").await;
    assert!(outgoing_storage_is_cleared(&client).await, "janus-vt-outgoing should be consumed on / from detail");

    // 5. Watch Now (/) <-> Manage Lineups (/rotations)
    install_pageswap_probe(&client).await;
    click_selector(&client, ".watch-now-customize").await;
    wait_for_navigation(&client, "/rotations", "navigated to Manage Lineups").await;
    let to_rotations = read_pageswap_probe(&client).await;
    let to_rotations_names = probe_names_with_prefix(&to_rotations, "vt-lineup-name-");
    assert!(!to_rotations_names.is_empty(), "expected vt-lineup-name-* on / -> /rotations: {to_rotations}");
    assert!(outgoing_storage_is_cleared(&client).await, "janus-vt-outgoing should be consumed on /rotations");

    install_pageswap_probe(&client).await;
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "returned to Watch Now from Manage Lineups").await;
    let from_rotations = read_pageswap_probe(&client).await;
    let from_rotations_names = probe_names_with_prefix(&from_rotations, "vt-lineup-name-");
    assert!(!from_rotations_names.is_empty(), "expected vt-lineup-name-* on /rotations -> /: {from_rotations}");
    assert!(outgoing_storage_is_cleared(&client).await, "janus-vt-outgoing should be consumed on / from /rotations");

    client.close().await.unwrap();
}
