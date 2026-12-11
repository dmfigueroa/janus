# Create and edit a watchlist

Create a watchlist, edit its metadata and order mode, and verify persisted changes.

## Sub-features

- Open `/watchlists` and choose Create New List.
- Save a named list and confirm the card appears after reload.
- Open the list and use its actions menu to edit name, description and order mode.
- Save and reload, then verify the metadata and order mode.
- Cancel another create dialog and confirm no row was added.

## How to get to it (user POV)

Use the bottom navigation and the page actions described above.

## Driving it with verify-janus

Preconditions:

- Launch `.agents/skills/verify/scripts/verify-janus launch --run-id create-and-edit-watchlist`.
- Run `doctor --run-id create-and-edit-watchlist` before driving.
- The default demo has Marvel Cinematic Universe, Star Wars, Anime & Manga and Reading List.

Use `drive --run-id create-and-edit-watchlist --target v2` with the steps above. Capture ARIA
snapshots and screenshots after each mutation. Use `db` to inspect persisted rows
and reload before claiming persistence. Clean up the run after verification.

## Gotchas

Do not use a production database. Provider search needs real credentials.
Report any missing control or fixture precondition as unverified. Never weaken a
journey assertion to make it pass.
