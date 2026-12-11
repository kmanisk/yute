# Card metadata

Yute keeps video-card metadata structured as views, publication/schedule text, live state and badges. Rendering may shorten text to fit a terminal row, but it preserves views and publication age before channel text.

## Fallback order

1. Renderer-native `viewCountText` / `shortViewCountText` and `publishedTimeText`, or typed metadata rows.
2. Renderer accessibility labels when a count or date is absent from the visible metadata structure.
3. The existing bounded visible-card metadata lookup. It runs at most two requests concurrently, fills only missing fields, and writes the enriched Home feed back to the account-namespaced feed cache.

`YUTE_TRACE=1` emits parsed/skipped counters for video, lockup, tile, Shorts, playlist and channel renderers. `yute doctor` reports the same counters after its normal read-only InnerTube probe. Raw response bodies, URLs, tokens and account data are not logged.

## Magale count check

The reported `31M` versus `4.4M` discrepancy is two different uploads, not a count-unit conversion bug. A read-only yt-dlp search on 2026-11-01 returned:

- `FhhA5purigQ` — “Magale - Music Video …” — about 31.3M views.
- `fLnMzPk_p_M` — “Magale Video Song …” — about 4.63M views.

Both are listed under Think Music India, so title similarity can make them look like one listing in screenshots. Compare video IDs before comparing counts.
