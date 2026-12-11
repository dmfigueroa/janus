# Watch Now and custom lineups

Manage custom lineups and rotate eligible watchlists from Watch Now.

## Sub-features

- Open `/` and inspect the active lineup.
- Open `/rotations` and create a custom lineup with seeded watchlists.
- Return to `/`, select the lineup and confirm its eligible lists.
- Mark an item watched or skip a turn, then confirm the changed order after reload.

## How to get to it (user POV)

Use the bottom navigation and the page actions described above.

## Driving it with verify-janus

Preconditions:

- Launch `.agents/skills/verify/scripts/verify-janus launch --run-id watch-now-and-lineups`.
- Run `doctor --run-id watch-now-and-lineups` before driving.
- The default demo has Marvel Cinematic Universe, Star Wars, Anime & Manga and Reading List.

Use `drive --run-id watch-now-and-lineups --target v2` with the steps above. Capture ARIA
snapshots and screenshots after each mutation. Use `db` to inspect persisted rows
and reload before claiming persistence. Clean up the run after verification.

## Gotchas

Do not use a production database. Provider search needs real credentials.
Report any missing control or fixture precondition as unverified. Never weaken a
journey assertion to make it pass.
