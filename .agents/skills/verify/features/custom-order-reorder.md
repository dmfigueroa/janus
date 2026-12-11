# Custom-order item reordering

Reorder items with keyboard controls and verify stored ranks after reload.

## Sub-features

- Open `/watchlists/4` for Reading List.
- Move The Name of the Wind using its keyboard reorder control.
- Wait for the save announcement and reload the page.
- Confirm displayed order and SQLite custom_rank values agree.

## How to get to it (user POV)

Use the bottom navigation and the page actions described above.

## Driving it with verify-janus

Preconditions:

- Launch `.agents/skills/verify/scripts/verify-janus launch --run-id custom-order-reorder`.
- Run `doctor --run-id custom-order-reorder` before driving.
- The default demo has Marvel Cinematic Universe, Star Wars, Anime & Manga and Reading List.

Use `drive --run-id custom-order-reorder --target v2` with the steps above. Capture ARIA
snapshots and screenshots after each mutation. Use `db` to inspect persisted rows
and reload before claiming persistence. Clean up the run after verification.

## Gotchas

Do not use a production database. Provider search needs real credentials.
Report any missing control or fixture precondition as unverified. Never weaken a
journey assertion to make it pass.
