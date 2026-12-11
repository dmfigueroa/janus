# Browse and search watchlists

Browse watchlist cards, search names, clear the query and open a detail page.

## Sub-features

- Open My Lists at `/watchlists`.
- Search for `star` and confirm only Star Wars remains.
- Clear the query and confirm all four seeded lists return.
- Open Star Wars and confirm its timeline.

## How to get to it (user POV)

Use the bottom navigation and the page actions described above.

## Driving it with verify-janus

Preconditions:

- Launch `.agents/skills/verify/scripts/verify-janus launch --run-id watchlists-browse-and-search`.
- Run `doctor --run-id watchlists-browse-and-search` before driving.
- The default demo has Marvel Cinematic Universe, Star Wars, Anime & Manga and Reading List.

Use `drive --run-id watchlists-browse-and-search --target v2` with the steps above. Capture ARIA
snapshots and screenshots after each mutation. Use `db` to inspect persisted rows
and reload before claiming persistence. Clean up the run after verification.

## Gotchas

Do not use a production database. Provider search needs real credentials.
Report any missing control or fixture precondition as unverified. Never weaken a
journey assertion to make it pass.
