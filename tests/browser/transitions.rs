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
            return [...document.querySelectorAll('*')].every(
              (el) => !el.style.viewTransitionName && !el.style.viewTransitionClass,
            );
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
    let reduced_names: Vec<_> =
        computed_transition_names(&client).await.into_iter().filter(|name| name != "root").collect();
    assert!(
        reduced_names.is_empty(),
        "expected no computed view-transition-name under reduced motion, got: {reduced_names:?}"
    );

    click_selector(&client, r#".watchlist-card[data-watchlist-id="41"] .card-cover"#).await;
    wait_for_navigation(&client, "/watchlists/41", "navigated to watchlist 41").await;
    let detail_reduced_names: Vec<_> =
        computed_transition_names(&client).await.into_iter().filter(|name| name != "root").collect();
    assert!(
        detail_reduced_names.is_empty(),
        "expected no computed view-transition-name on detail under reduced motion, got: {detail_reduced_names:?}"
    );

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
              const types = event.viewTransition ? [...event.viewTransition.types] : [];
              sessionStorage.setItem('janus-vt-probe', JSON.stringify({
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

async fn computed_transition_names(client: &fantoccini::Client) -> Vec<String> {
    let result = client
        .execute(
            r#"
            const counts = new Map();
            for (const el of document.querySelectorAll('*')) {
              const name = getComputedStyle(el).viewTransitionName;
              if (name && name !== 'none') {
                counts.set(name, (counts.get(name) || 0) + 1);
              }
            }
            const names = [...counts.keys()];
            const duplicates = [...counts.entries()].filter(([, count]) => count > 1);
            return { names, duplicates };
            "#,
            vec![],
        )
        .await
        .unwrap();
    let duplicates = result["duplicates"].as_array().cloned().unwrap_or_default();
    assert!(duplicates.is_empty(), "duplicate computed view-transition-name values found: {duplicates:?}");
    result["names"].as_array().into_iter().flatten().filter_map(|item| item.as_str().map(str::to_owned)).collect()
}

fn names_with_prefix(names: &[String], prefix: &str) -> Vec<String> {
    names.iter().filter(|name| name.starts_with(prefix)).cloned().collect()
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
    let lists_names = computed_transition_names(&client).await;
    let lists_arts = names_with_prefix(&lists_names, "vt-wl-art-");
    assert!(!lists_arts.is_empty(), "expected server-rendered vt-wl-art-* on /watchlists: {lists_names:?}");

    install_pageswap_probe(&client).await;
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "navigated to Watch Now from bottom bar").await;

    let to_watch_now = read_pageswap_probe(&client).await;
    assert_eq!(to_watch_now["hasTransition"].as_bool(), Some(true), "{to_watch_now}");
    assert!(
        to_watch_now["types"].as_array().is_some_and(|types| types.iter().any(|item| item == "tab")),
        "expected tab transition type: {to_watch_now}"
    );
    let watch_now_names = computed_transition_names(&client).await;
    let watch_now_arts = names_with_prefix(&watch_now_names, "vt-wl-art-");
    assert!(
        watch_now_arts.iter().any(|name| lists_arts.contains(name)),
        "expected overlapping vt-wl-art-* between /watchlists ({lists_arts:?}) and / ({watch_now_arts:?})"
    );

    // 2. "/" -> bottom bar "/watchlists" (My Lists)
    install_pageswap_probe(&client).await;
    click_selector(&client, r#"#primary-nav a[href="/watchlists"]"#).await;
    wait_for_navigation(&client, "/watchlists", "navigated to My Lists from bottom bar").await;

    let to_lists = read_pageswap_probe(&client).await;
    assert_eq!(to_lists["hasTransition"].as_bool(), Some(true), "{to_lists}");
    assert!(
        to_lists["types"].as_array().is_some_and(|types| types.iter().any(|item| item == "tab")),
        "expected tab transition type: {to_lists}"
    );
    let returned_lists_names = computed_transition_names(&client).await;
    let returned_lists_arts = names_with_prefix(&returned_lists_names, "vt-wl-art-");
    assert!(
        returned_lists_arts.iter().any(|name| watch_now_arts.contains(name)),
        "expected overlapping vt-wl-art-* between / ({watch_now_arts:?}) and /watchlists ({returned_lists_arts:?})"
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
        let stage_names = computed_transition_names(&client).await;
        let stage_arts = names_with_prefix(&stage_names, "vt-wl-art-");
        assert!(!stage_arts.is_empty(), "expected server-rendered vt-wl-art-* on stage: {stage_names:?}");
        assert!(
            stage_arts.iter().any(|name| returned_lists_arts.contains(name)),
            "expected overlapping vt-wl-art-* between /watchlists ({returned_lists_arts:?}) and stage ({stage_arts:?})"
        );

        install_pageswap_probe(&client).await;
        click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
        wait_for_navigation(&client, "/", "navigated from stage to picker via bottom bar").await;

        let stage_to_picker = read_pageswap_probe(&client).await;
        assert_eq!(stage_to_picker["hasTransition"].as_bool(), Some(true), "{stage_to_picker}");
        let picker_names = computed_transition_names(&client).await;
        let picker_arts = names_with_prefix(&picker_names, "vt-wl-art-");
        assert!(
            picker_arts.iter().any(|name| stage_arts.contains(name)),
            "expected overlapping vt-wl-art-* between stage ({stage_arts:?}) and picker ({picker_arts:?})"
        );
    }

    // 4. /watchlists -> /watchlists/41 -> bottom bar "/"
    client.goto(&format!("{base}/watchlists")).await.unwrap();
    wait_for_transitions_idle(&client).await;
    click_selector(&client, r#".watchlist-card[data-watchlist-id="41"] .card-cover"#).await;
    wait_for_navigation(&client, "/watchlists/41", "navigated to watchlist 41").await;
    let detail_names = computed_transition_names(&client).await;
    assert!(
        detail_names.iter().any(|name| name == "vt-wl-art-41"),
        "expected server-rendered vt-wl-art-41 on /watchlists/41: {detail_names:?}"
    );
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "navigated from watchlist 41 to Watch Now via bottom bar").await;

    // 5. Watch Now (/) <-> Manage Lineups (/rotations)
    let home_lineup_titles = names_with_prefix(&computed_transition_names(&client).await, "vt-lineup-title-");
    assert!(!home_lineup_titles.is_empty(), "expected server-rendered vt-lineup-title-* on /");
    click_selector(&client, ".watch-now-customize").await;
    wait_for_navigation(&client, "/rotations", "navigated to Manage Lineups").await;
    let rotations_lineup_titles = names_with_prefix(&computed_transition_names(&client).await, "vt-lineup-title-");
    assert!(
        rotations_lineup_titles.iter().any(|name| home_lineup_titles.contains(name)),
        "expected overlapping vt-lineup-title-* between / ({home_lineup_titles:?}) and /rotations ({rotations_lineup_titles:?})"
    );
    click_selector(&client, r#"#primary-nav a[href="/"]"#).await;
    wait_for_navigation(&client, "/", "returned to Watch Now from Manage Lineups").await;
    let returned_home_titles = names_with_prefix(&computed_transition_names(&client).await, "vt-lineup-title-");
    assert!(
        returned_home_titles.iter().any(|name| rotations_lineup_titles.contains(name)),
        "expected overlapping vt-lineup-title-* between /rotations ({rotations_lineup_titles:?}) and / ({returned_home_titles:?})"
    );

    client.close().await.unwrap();
}
