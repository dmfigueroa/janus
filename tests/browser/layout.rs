use crate::harness::{base_url, open_client, set_viewport, wait_until};
use std::time::Duration;

fn relative_luminance(channel: f64) -> f64 {
    if channel <= 0.03928 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) }
}

fn parse_rgb(value: &str) -> [f64; 3] {
    let numbers: Vec<f64> = value
        .split(|ch: char| !(ch.is_ascii_digit() || ch == '.'))
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f64>().ok())
        .collect();
    assert!(numbers.len() >= 3, "unsupported computed CSS color: {value:?}");
    if value.starts_with("color(srgb") {
        [numbers[0], numbers[1], numbers[2]]
    } else {
        [numbers[0] / 255.0, numbers[1] / 255.0, numbers[2] / 255.0]
    }
}

fn contrast_ratio(foreground: &str, background: &str) -> f64 {
    let [fr, fg, fb] = parse_rgb(foreground).map(relative_luminance);
    let [br, bg, bb] = parse_rgb(background).map(relative_luminance);
    let fg_l = 0.2126 * fr + 0.7152 * fg + 0.0722 * fb;
    let bg_l = 0.2126 * br + 0.7152 * bg + 0.0722 * bb;
    (fg_l.max(bg_l) + 0.05) / (fg_l.min(bg_l) + 0.05)
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn watchlists_home_responsive_grid_and_search_clear_layout() {
    let base = base_url().await;
    let client = open_client().await;

    for (width, height, expected_columns) in [(320_u32, 568_u32, 2_u64), (390, 844, 2), (768, 1024, 4), (1280, 800, 4)]
    {
        set_viewport(&client, width, height).await;
        client.goto(&format!("{base}/watchlists")).await.unwrap();
        let measured = client
            .execute(
                r#"
                const grid = [...document.querySelectorAll('.watchlist-grid')]
                  .find((el) => !el.closest('details:not([open])') && el.getClientRects().length > 0);
                const cards = grid ? [...grid.querySelectorAll('.watchlist-card')].map((c) => {
                  const r = c.getBoundingClientRect();
                  return { left: r.left, right: r.right, width: r.width };
                }) : [];
                const clear = document.querySelector('.search-field .clear-search');
                return {
                  columns: grid ? getComputedStyle(grid).gridTemplateColumns.split(/\s+/).filter(Boolean).length : 0,
                  cardCount: cards.length,
                  widestCard: Math.max(0, ...cards.map((c) => c.width)),
                  overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
                  clearDisplay: clear ? getComputedStyle(clear).display : null,
                };
                "#,
                vec![],
            )
            .await
            .unwrap();
        let label = format!("{width}x{height}");
        assert_eq!(measured["overflow"].as_i64(), Some(0), "{label}: {measured}");
        assert_eq!(measured["columns"].as_u64(), Some(expected_columns), "{label}: {measured}");
        assert!(measured["cardCount"].as_u64().unwrap_or(0) >= expected_columns, "{label}: {measured}");
        assert!(measured["widestCard"].as_f64().unwrap_or(999.0) <= 220.5, "{label}: {measured}");
        assert_eq!(measured["clearDisplay"].as_str(), Some("none"), "{label}: empty search must hide clear button");
    }

    // Populated search reveals clear control inside the trailing half of the search field.
    set_viewport(&client, 390, 844).await;
    client.goto(&format!("{base}/watchlists?query=Layout")).await.unwrap();
    let search_clear = client
        .execute(
            r#"
            const field = document.querySelector('.search-field').getBoundingClientRect();
            const input = document.querySelector('#query').getBoundingClientRect();
            const clear = document.querySelector('.search-field .clear-search');
            const rect = clear.getBoundingClientRect();
            return {
              display: getComputedStyle(clear).display,
              insideField: rect.left >= field.left - 1 && rect.right <= field.right + 1 && rect.top >= field.top - 1 && rect.bottom <= field.bottom + 1,
              trailingHalf: rect.left >= field.left + field.width / 2,
              verticalDelta: Math.abs((rect.top + rect.bottom) / 2 - (input.top + input.bottom) / 2),
            };
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_ne!(search_clear["display"].as_str(), Some("none"));
    assert_eq!(search_clear["insideField"].as_bool(), Some(true), "{search_clear}");
    assert_eq!(search_clear["trailingHalf"].as_bool(), Some(true), "{search_clear}");
    assert!(search_clear["verticalDelta"].as_f64().unwrap_or(99.0) <= 1.5, "{search_clear}");

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn dialog_stays_centered_in_viewport_after_scrolling() {
    let base = base_url().await;
    let client = open_client().await;

    for (width, height) in [(1280_u32, 900_u32), (390, 844)] {
        set_viewport(&client, width, height).await;
        client.goto(&format!("{base}/watchlists")).await.unwrap();
        client
            .execute(
                r#"
                window.scrollTo(0, 600);
                document.getElementById('watchlist-dialog').showModal();
                "#,
                vec![],
            )
            .await
            .unwrap();
        wait_until(Duration::from_secs(5), "dialog settled", || {
            let client = client.clone();
            async move {
                client
                    .execute(
                        "const d = document.getElementById('watchlist-dialog'); return Boolean(d && d.open && parseFloat(getComputedStyle(d).opacity) === 1);",
                        vec![],
                    )
                    .await
                    .ok()
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
            }
        })
        .await;
        let bounds = client
            .execute(
                r#"
                const rect = document.getElementById('watchlist-dialog').getBoundingClientRect();
                return {
                  top: rect.top,
                  left: rect.left,
                  right: rect.right,
                  bottom: rect.bottom,
                  vw: window.innerWidth,
                  vh: window.innerHeight,
                  scrollY: window.scrollY,
                };
                "#,
                vec![],
            )
            .await
            .unwrap();
        assert!(bounds["scrollY"].as_f64().unwrap_or(0.0) > 0.0, "{bounds}");
        assert!(bounds["top"].as_f64().unwrap_or(-1.0) >= 0.0, "{bounds}");
        assert!(bounds["left"].as_f64().unwrap_or(-1.0) >= 0.0, "{bounds}");
        assert!(bounds["right"].as_f64().unwrap_or(9999.0) <= bounds["vw"].as_f64().unwrap(), "{bounds}");
        assert!(bounds["bottom"].as_f64().unwrap_or(9999.0) <= bounds["vh"].as_f64().unwrap(), "{bounds}");
    }

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn mobile_native_css_invariants_and_index_row_alignment() {
    let base = base_url().await;
    let client = open_client().await;
    set_viewport(&client, 390, 844).await;

    client.goto(&format!("{base}/watchlists")).await.unwrap();
    let baseline = client
        .execute(
            r#"
            const viewport = document.querySelector('meta[name="viewport"]')?.content ?? '';
            const lightTheme = document.querySelector('meta[name="theme-color"][media="(prefers-color-scheme: light)"]')?.content;
            const darkTheme = document.querySelector('meta[name="theme-color"][media="(prefers-color-scheme: dark)"]')?.content;
            const htmlStyle = getComputedStyle(document.documentElement);
            const bodyStyle = getComputedStyle(document.body);
            const navStyle = getComputedStyle(document.querySelector('.nav-item'));
            return {
              viewport,
              lightTheme,
              darkTheme,
              htmlOverscroll: htmlStyle.overscrollBehavior,
              bodyOverscroll: bodyStyle.overscrollBehavior,
              navTouchAction: navStyle.touchAction,
              navSelect: navStyle.userSelect,
            };
            "#,
            vec![],
        )
        .await
        .unwrap();
    let viewport = baseline["viewport"].as_str().unwrap_or("");
    assert!(viewport.contains("viewport-fit=cover"), "{baseline}");
    assert!(viewport.contains("interactive-widget=resizes-content"), "{baseline}");
    assert!(!viewport.contains("user-scalable=no"), "{baseline}");
    assert_eq!(baseline["lightTheme"].as_str(), Some("#ffffff"));
    assert_eq!(baseline["darkTheme"].as_str(), Some("#141218"));
    assert_eq!(baseline["htmlOverscroll"].as_str(), Some("auto"));
    assert_eq!(baseline["bodyOverscroll"].as_str(), Some("auto"));
    assert_eq!(baseline["navTouchAction"].as_str(), Some("manipulation"));
    assert_eq!(baseline["navSelect"].as_str(), Some("none"));

    // Check drag-handle touch-action on /rotations.
    client.goto(&format!("{base}/rotations")).await.unwrap();
    let handle_touch_action = client
        .execute("return getComputedStyle(document.querySelector('.lineup-drag-handle')).touchAction;", vec![])
        .await
        .unwrap();
    assert_eq!(handle_touch_action.as_str(), Some("none"));

    // Check Index watched toggle contrast & vertical centering on tall rows.
    client.goto(&format!("{base}/watchlists/41?unwatched=true")).await.unwrap();
    let row = client
        .execute(
            r#"
            const el = document.querySelector('[data-item-id="101"]');
            const status = el.querySelector('.item-status');
            const rowBg = getComputedStyle(el).backgroundColor;
            const bg = (rowBg === 'rgba(0, 0, 0, 0)' || rowBg === 'transparent')
              ? getComputedStyle(document.body).backgroundColor
              : rowBg;
            const mid = (selector) => {
              const r = el.querySelector(selector).getBoundingClientRect();
              return { mid: r.top + r.height / 2, height: r.height };
            };
            return {
              borderColor: getComputedStyle(status).borderColor,
              background: bg,
              handleTouchAction: getComputedStyle(el.querySelector('.reorder-handle')).touchAction,
              summary: mid('summary.index-pick'),
              handle: mid('.reorder-handle'),
              menu: mid('.item-actions-trigger'),
              status: mid('.item-status'),
              chevron: mid('.index-chevron'),
            };
            "#,
            vec![],
        )
        .await
        .unwrap();
    assert_eq!(row["handleTouchAction"].as_str(), Some("none"));
    let ratio = contrast_ratio(row["borderColor"].as_str().unwrap(), row["background"].as_str().unwrap());
    assert!(ratio >= 3.0, "watched toggle contrast {ratio:.2}:1 < 3:1 ({row})");
    let summary_mid = row["summary"]["mid"].as_f64().unwrap();
    for part in ["handle", "menu", "status", "chevron"] {
        let delta = (row[part]["mid"].as_f64().unwrap() - summary_mid).abs();
        assert!(delta <= 1.5, "{part} vertical center drift {delta}px ({row})");
    }

    client.close().await.unwrap();
}

#[tokio::test]
#[ignore = "Large WebDriver smoke test: run with cargo test --locked --test browser -- --ignored --test-threads=1"]
async fn frontend_ui_engineering_a11y_contrast_and_breakpoints() {
    let base = base_url().await;
    let client = open_client().await;

    for (width, height) in [(320_u32, 568_u32), (768, 1024), (1024, 768), (1440, 900)] {
        set_viewport(&client, width, height).await;
        for route in ["/", "/watchlists", "/watchlists/41", "/rotations", "/search"] {
            client.goto(&format!("{base}{route}")).await.unwrap();
            let audit = client
                .execute(
                    r##"
                    const skip = document.querySelector('a.skip-link[href="#main-content"]');
                    const main = document.querySelector('main#main-content');
                    const headings = [...(main?.querySelectorAll('h1, h2, h3, h4, h5, h6') ?? [])]
                      .filter((el) => !el.closest('dialog:not([open])'))
                      .map((el) => Number(el.tagName[1]));
                    let skipped = false;
                    for (let i = 1; i < headings.length; i += 1) {
                      if (headings[i] > headings[i - 1] + 1) skipped = true;
                    }
                    const missingAlt = [...document.querySelectorAll('img')].filter((img) => !img.hasAttribute('alt')).length;
                    return {
                      hasSkip: Boolean(skip),
                      hasMain: Boolean(main),
                      h1Count: headings.filter((level) => level === 1).length,
                      skipped,
                      headings,
                      missingAlt,
                      overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
                    };
                    "##,
                    vec![],
                )
                .await
                .unwrap();
            assert_eq!(audit["hasSkip"].as_bool(), Some(true), "{width}x{height} {route}: {audit}");
            assert_eq!(audit["hasMain"].as_bool(), Some(true), "{width}x{height} {route}: {audit}");
            assert_eq!(audit["h1Count"].as_u64(), Some(1), "{width}x{height} {route}: {audit}");
            assert_eq!(audit["skipped"].as_bool(), Some(false), "{width}x{height} {route}: {audit}");
            assert_eq!(audit["missingAlt"].as_u64(), Some(0), "{width}x{height} {route}: {audit}");
            assert_eq!(audit["overflow"].as_i64(), Some(0), "{width}x{height} {route}: {audit}");
        }
    }

    set_viewport(&client, 1280, 800).await;
    client.goto(&format!("{base}/rotations")).await.unwrap();
    let colors = client
        .execute(
            r#"
            const btn = document.querySelector('.ui-btn-accent');
            const danger = document.querySelector('.lineup-manage-error');
            const bodyBg = getComputedStyle(document.body).backgroundColor;
            const subtle = getComputedStyle(document.documentElement).getPropertyValue('--bg-subtle').trim();
            const probe = document.createElement('span');
            probe.className = 'ui-muted';
            probe.style.backgroundColor = subtle;
            document.body.append(probe);
            const probeStyle = getComputedStyle(probe);
            const result = {
              btnFg: getComputedStyle(btn).color,
              btnBg: getComputedStyle(btn).backgroundColor,
              dangerFg: getComputedStyle(danger).color,
              bodyBg,
              mutedFg: probeStyle.color,
              subtleBg: probeStyle.backgroundColor,
            };
            probe.remove();
            return result;
            "#,
            vec![],
        )
        .await
        .unwrap();
    let btn_ratio = contrast_ratio(colors["btnFg"].as_str().unwrap(), colors["btnBg"].as_str().unwrap());
    let danger_ratio = contrast_ratio(colors["dangerFg"].as_str().unwrap(), colors["bodyBg"].as_str().unwrap());
    let muted_ratio = contrast_ratio(colors["mutedFg"].as_str().unwrap(), colors["subtleBg"].as_str().unwrap());
    assert!(btn_ratio >= 4.5, "accent button contrast {btn_ratio:.2}:1 < 4.5:1 ({colors})");
    assert!(danger_ratio >= 4.5, "danger text contrast {danger_ratio:.2}:1 < 4.5:1 ({colors})");
    assert!(muted_ratio >= 4.5, "muted-on-subtle contrast {muted_ratio:.2}:1 < 4.5:1 ({colors})");

    client.close().await.unwrap();
}
