-- Legacy lightweight SQL fixture (2,000 watchlists / 9,000 items).
-- For all benchmarks and performance work, use the default 1M+ item stress dataset instead:
--   cargo xtask bench seed /tmp/janus-bench-stress.sqlite
--   cargo xtask bench run --database-path /tmp/janus-bench-stress.sqlite
BEGIN;
DELETE FROM watchlist_items;
DELETE FROM watchlists;

WITH RECURSIVE seq(n) AS (
  SELECT 1
  UNION ALL
  SELECT n + 1 FROM seq WHERE n < 2000
)
INSERT INTO watchlists (
  id, name, description, item_order_mode, last_watched_at, paused_at, rotation_entry_position
)
SELECT
  n,
  printf('Bench List %04d', n),
  'bench fixture',
  CASE WHEN n % 5 = 0 THEN 'custom' ELSE 'release' END,
  CASE
    WHEN n % 10 = 0 THEN NULL
    ELSE printf('2024-01-%02dT12:00:00.000Z', (n % 28) + 1)
  END,
  CASE WHEN n % 10 = 9 THEN printf('2024-06-%02dT12:00:00.000Z', (n % 28) + 1) ELSE NULL END,
  CASE
    WHEN n % 10 = 0 OR n % 10 = 9 THEN NULL
    ELSE printf('%020d', 1000000 - n)
  END
FROM seq;

WITH RECURSIVE seq(n) AS (
  SELECT 1
  UNION ALL
  SELECT n + 1 FROM seq WHERE n < 2000
),
items(watchlist_id, item_ordinal) AS (
  SELECT n, 1 FROM seq WHERE n % 10 != 0
  UNION ALL
  SELECT n, 2 FROM seq WHERE n % 10 != 0
  UNION ALL
  SELECT n, 3 FROM seq WHERE n % 10 != 0
  UNION ALL
  SELECT n, 4 FROM seq WHERE n % 10 != 0
  UNION ALL
  SELECT n, 5 FROM seq WHERE n % 10 != 0
)
INSERT INTO watchlist_items (
  watchlist_id, tmdb_id, source, media_type, title, release_date, is_watched, custom_rank, poster_path
)
SELECT
  watchlist_id,
  printf('bench-%d-%d', watchlist_id, item_ordinal),
  'bench',
  'movie',
  printf('Item %d-%d', watchlist_id, item_ordinal),
  printf('2020-%02d-%02d', ((item_ordinal - 1) % 12) + 1, ((watchlist_id + item_ordinal) % 28) + 1),
  CASE
    WHEN watchlist_id % 10 = 8 THEN 1
    WHEN item_ordinal <= 2 THEN 1
    ELSE 0
  END,
  CASE WHEN watchlist_id % 5 = 0 THEN item_ordinal ELSE NULL END,
  printf('/bench/poster-%d-%d.jpg', watchlist_id, item_ordinal)
FROM items;

COMMIT;
