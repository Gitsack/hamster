# Release selection

Administrators can use **Find releases** from a movie, show, album or book. For one episode, choose it in the show picker. Search uses the enabled Newznab and Prowlarr sources. Results use the configured quality profile, including custom formats, when available. Album and book profiles come from the artist or author. Ranking relies on release names and advertised sizes. Check the actual title and episode before confirming, especially for aliases, remakes and sets.

**Find the best match** uses the stored library title, independent of edits to the manual query. It requires an assigned or explicitly selected quality profile. The default client is the first enabled, supported client by priority that matches the protocol of the best eligible release. Selecting a specific client limits eligible results to its protocol. Preview makes indexer requests. Only **Confirm download** sends a release to a client.

- **Preview missing item** checks for an item without a recorded file. At show level, it selects the first requested missing episode outside the active queue.
- **Preview new copy** requires an existing file record. With a show or season, it selects one existing episode outside the active queue. Existing files are kept. New copies are flagged for manual import and never trigger the Rust automatic importer. The application does not blacklist existing files or remove requests.
- Each preview covers one release. If an episode has no eligible match, choose another explicitly. Completed releases with the same title for the target are skipped. A release title alone cannot identify copies downloaded outside Hamster.

## Admin API

Use the following item prefixes under `/api/v1`.

- `/movies/{id}`
- `/albums/{id}`
- `/books/{id}`
- `/tvshows/{id}`
- `/tvshows/{id}/episodes/{episode}`

For manual selection, append `/releases` and send GET. An optional `q` changes the search query. Add `includeClients=true` to receive the results, client list and unavailable indexers in one object. POST to the same prefix with `/download` and a JSON object containing `token` and `downloadClientId`. A rejected result also requires the explicit `overrideProfile: true` option. Active queue entries and blacklists still apply.

For a best-match preview, POST `{}` to `/search` or `/redownload` after the item prefix. Optional UUID fields are `qualityProfileId` and `downloadClientId`. Season-specific new copies also support `/tvshows/{id}/season/{number}/redownload`. Inspect the response. When `found` is true, confirm with a second POST to the same endpoint containing only the returned `confirmToken` field. A changed target, changed score, expired preview, incompatible client, active duplicate or newly blocked result requires a new preview.

Tokens are single-use, bound to the administrator and target, and expire after five minutes. They live in a bounded process-local cache. Use the same server instance for preview and confirmation. After an interrupted handoff check both Activity and the client before retrying.

## Activity and requests

Administrators can open **Activity → Queue → Requests and queue checks** to preview a missing request. GET `/api/v1/queue/requested-status?page=1` returns up to 50 missing library items, skipping active transfers. The list excludes private watchlist entries. Its `running` flag reports an in-flight manual request. No background search is scheduled.

POST `/api/v1/queue/search-requested` with `itemId` to preview a single entry. The episode ID identifies an episode. Omitting `itemId` selects the oldest eligible request with a profile. Optional `qualityProfileId` and `downloadClientId` work as above. Confirm by posting only `confirmToken` to the same endpoint. The server checks that the item is still requested before dispatch.

Queue checks have three further administrator endpoints.

- GET `/api/v1/queue/debug` returns aggregate counters and monitor status without client settings, remote history, paths or filenames.
- POST `/api/v1/queue/deduplicate` with `{}` previews duplicate pairs on the same client with identical case-insensitive release titles and matching linked targets. Send one returned pair of `pauseId` and `keepId` to pause the less advanced transfer. Use **Resume** to reverse this action.
- POST `/api/v1/queue/clear-failed` with an `ids` array of 1–200 failure IDs to archive those entries. Optional query parameter `severity` accepts `attention`, `routine` or `all`. In **Activity → Failed**, choose **Archived** and **Restore page** to restore entries, or include `restore: true` in the request. Archiving only changes the failure visibility flag.
