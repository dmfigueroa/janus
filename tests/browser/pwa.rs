use crate::harness::{base_url, open_client, set_viewport, wait_until};
use std::time::Duration;

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn pwa_manifest_service_worker_precache_scope_and_update_prompt() {
    let base = base_url().await;
    let client = open_client().await;
    set_viewport(&client, 390, 844).await;

    client.goto(&format!("{base}/watchlists")).await.unwrap();

    // 1. Manifest link and payload contract.
    let manifest = client
        .execute_async(
            r#"
            const [done] = arguments;
            const href = document.querySelector('link[rel="manifest"]')?.getAttribute('href');
            fetch('/manifest.webmanifest')
              .then(async (res) => ({
                href,
                contentType: res.headers.get('content-type'),
                body: await res.json(),
              }))
              .then(done);
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(manifest["href"].as_str(), Some("/manifest.webmanifest"));
    assert!(
        manifest["contentType"]
            .as_str()
            .unwrap_or("")
            .contains("application/manifest+json"),
        "{manifest}"
    );
    assert_eq!(manifest["body"]["name"].as_str(), Some("Janus"));
    assert_eq!(manifest["body"]["scope"].as_str(), Some("/"));
    assert_eq!(manifest["body"]["start_url"].as_str(), Some("/"));

    // 2. Service worker activates at / scope and precaches only versioned /static/* assets.
    wait_until(Duration::from_secs(15), "service worker activated", || {
        let client = client.clone();
        async move {
            client
                .execute_async(
                    r#"
                    const [done] = arguments;
                    navigator.serviceWorker.getRegistration()
                      .then((reg) => done(Boolean(reg && reg.active && reg.active.state === 'activated')));
                    "#,
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    let sw_and_cache = client
        .execute_async(
            r#"
            const [done] = arguments;
            (async () => {
              const reg = await navigator.serviceWorker.getRegistration();
              const names = await caches.keys();
              const v2Cache = names.find((name) => name.startsWith('janus-v2-'));
              const keys = v2Cache ? await (await caches.open(v2Cache)).keys() : [];
              const appCss = [...document.querySelectorAll('link[rel="stylesheet"]')].at(-1)?.getAttribute('href');
              done({
                scope: reg?.scope,
                scriptURL: reg?.active?.scriptURL,
                names,
                appCss,
                urls: keys.map((req) => req.url),
              });
            })();
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(
        sw_and_cache["scope"].as_str(),
        Some(format!("{base}/").as_str())
    );
    assert_eq!(
        sw_and_cache["scriptURL"].as_str(),
        Some(format!("{base}/sw.js").as_str())
    );
    let urls: Vec<&str> = sw_and_cache["urls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|value| value.as_str())
        .collect();
    let app_css = sw_and_cache["appCss"].as_str().unwrap();
    assert!(
        urls.iter().any(|url| url.ends_with(app_css)),
        "expected {app_css} in precache: {urls:?}"
    );
    assert!(
        !urls.iter().any(|url| url.ends_with("/watchlists")),
        "HTML pages must never be precached: {urls:?}"
    );

    // 3. Reload so the worker controls the page, then register an emulated update
    //    and verify the update prompt stays inside the viewport.
    client.goto(&format!("{base}/watchlists")).await.unwrap();
    wait_until(Duration::from_secs(10), "service worker controller attached", || {
        let client = client.clone();
        async move {
            client
                .execute(
                    "return Boolean(navigator.serviceWorker.controller && navigator.serviceWorker.controller.scriptURL.endsWith('/sw.js'));",
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    client
        .execute_async(
            r#"
            const [done] = arguments;
            navigator.serviceWorker
              .register('/sw.js?emulated-update=smoke', { scope: '/', updateViaCache: 'none' })
              .then(() => done(true));
            "#,
            vec![],
        )
        .await
        .unwrap();
    wait_until(Duration::from_secs(15), "#pwa-update prompt visible", || {
        let client = client.clone();
        async move {
            client
                .execute(
                    "const el = document.getElementById('pwa-update'); return Boolean(el && !el.hidden && el.getBoundingClientRect().height > 0);",
                    vec![],
                )
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
        }
    })
    .await;

    let prompt = client
        .execute(
            r#"
            const el = document.getElementById('pwa-update');
            const rect = el.getBoundingClientRect();
            const message = el.querySelector('.notification-message')?.textContent?.trim();
            return {
              message,
              x: rect.left,
              y: rect.top,
              right: rect.right,
              bottom: rect.bottom,
              vw: window.innerWidth,
              vh: window.innerHeight,
            };
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(prompt["message"].as_str(), Some("Update available"));
    assert!(prompt["x"].as_f64().unwrap_or(-1.0) >= 0.0, "{prompt}");
    assert!(prompt["y"].as_f64().unwrap_or(-1.0) >= 0.0, "{prompt}");
    assert!(
        prompt["right"].as_f64().unwrap_or(9999.0) <= prompt["vw"].as_f64().unwrap(),
        "{prompt}"
    );
    assert!(
        prompt["bottom"].as_f64().unwrap_or(9999.0) <= prompt["vh"].as_f64().unwrap(),
        "{prompt}"
    );

    client.close().await.unwrap();
}
