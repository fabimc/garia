# Filter by name

Filter by name lets a user type into the list search box to narrow visible downloads by file name or tag and clear the filter afterward.

## Sub-features

- `name-filter-type` narrows the list to matching file names and tags.
- `name-filter-empty` shows the empty state when nothing matches.
- `name-filter-clear` restores the unfiltered list.

## How to get to it (user POV)

- Focus the search field in the header toolbar and type a query.
- Press Ctrl+F to focus the search field.
- Choose the clear control on the search field, or Clear search in the empty state.

## Driving it with control-garia

Preconditions:

- `./helpers/control-garia doctor` reports `ok: true`.
- Sidebar filter is All Downloads.
- Seeded catalog includes `Ubuntu 24.04 Desktop.iso`.

- **Type a match.** Fill the name filter. Run `./helpers/control-garia browser fill --css '#name-filter' --value Ubuntu`. Visible `#download-list .dl-item:not(.hidden)` rows include Ubuntu and exclude `annual-report.pdf`. `#view-count` reads `1 item` when Ubuntu is the only match. `#name-filter-clear` is visible.
- **Empty query.** Replace the value with a nonsense string. Run `./helpers/control-garia browser fill --css '#name-filter' --value volcano-not-present`. `#empty-state` is visible, `#empty-title` reads `Nothing matches this view`, and `#empty-action` offers Clear search.
- **Clear.** Choose clear. Run `./helpers/control-garia browser click --css '#name-filter-clear'`. The filter value is empty, focus returns to `#name-filter`, and the seeded rows return.
- **Proof.** With `Ubuntu` applied, run `./helpers/control-garia browser snapshot --path filter-by-name/ubuntu.aria.txt` and `./helpers/control-garia browser screenshot --path filter-by-name/ubuntu.png`. Artifacts show the query effect and matching row.

## Gotchas

- Name filter is not the sidebar Library filter. A row shows only when it matches both.
- There is no debounce. Lists over 64 rows filter in slices, and a filter pass waits while a poll is updating the list. Wait for the visible rows before asserting counts.
- `annual-report.pdf` is a completed row, so it is visible under All Downloads and hidden under Active. Start this journey on All Downloads.
- The query is trimmed and case-insensitive, and it matches tags as well as the file name.
