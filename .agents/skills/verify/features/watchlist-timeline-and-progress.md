# Watchlist timeline and progress

Inspect a timeline, filter watched items and persist watched-state changes.

## Sub-features

- Open `/watchlists/1` for Marvel Cinematic Universe.
- Confirm progress and switch All and Unwatched filters.
- Search an item title and confirm matching timeline rows.
- Mark an unwatched item watched, reload and verify progress and stored state.

## How to get to it (user POV)

Use the bottom navigation and the page actions described above.

## Driving it with verify-janus

Preconditions:

- Launch `.agents/skills/verify/scripts/verify-janus launch --run-id watchlist-timeline-and-progress`.
- Run `doctor --run-id watchlist-timeline-and-progress` before driving.
- The default demo has Marvel Cinematic Universe, Star Wars, Anime & Manga and Reading List.

Use `drive --run-id watchlist-timeline-and-progress --target v2` with the steps above. Capture ARIA
snapshots and screenshots after each mutation. Use `db` to inspect persisted rows
and reload before claiming persistence. Clean up the run after verification.

## Gotchas

Do not use a production database. Provider search needs real credentials.
Report any missing control or fixture precondition as unverified. Never weaken a
journey assertion to make it pass.
