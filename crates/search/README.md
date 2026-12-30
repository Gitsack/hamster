# Release selection

Administrators can use **Find releases** from a movie, show, album or book. The search starts when the dialog opens. Choosing an episode or editing the search keeps downloads linked to that library item. Use Direct search for an unlinked download. Search uses the enabled Newznab and Prowlarr sources. Results use the configured quality profile, including custom formats, when available. Album and book profiles come from the artist or author. Ranking relies on release names and advertised sizes. Check the actual title and episode before confirming, especially for aliases, remakes and sets.

**Best match** uses the stored library title, independent of edits to the manual query. It requires an assigned or explicitly selected quality profile. The default client is the first enabled, supported client by priority that matches the protocol of the best eligible release. Selecting a specific client limits eligible results to its protocol. Preview makes indexer requests. In this manual flow, **Confirm download** sends the release to a client.

- **Preview best match** checks for an item without a recorded file. At show level, it selects the first requested missing episode outside the active queue.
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

Administrators can open **Activity → Queue → Requests and queue checks** to preview a missing request. GET `/api/v1/queue/requested-status?page=1` returns up to 50 missing library items, skipping active transfers. The list excludes private watchlist entries. Its `running` flag reports an in-flight manual request. The separate Automation settings control background searches.

POST `/api/v1/queue/search-requested` with `itemId` to preview a single entry. The episode ID identifies an episode. Omitting `itemId` selects the oldest eligible request with a profile. Optional `qualityProfileId` and `downloadClientId` work as above. Confirm by posting only `confirmToken` to the same endpoint. The server checks that the item is still requested before dispatch.

Queue checks have three further administrator endpoints.

- GET `/api/v1/queue/debug` returns aggregate counters and monitor status without client settings, remote history, paths or filenames.
- POST `/api/v1/queue/deduplicate` with `{}` previews duplicate pairs on the same client with identical case-insensitive release titles and matching linked targets. Send one returned pair of `pauseId` and `keepId` to pause the less advanced transfer. Use **Resume** to reverse this action.
- POST `/api/v1/queue/clear-failed` with an `ids` array of 1–200 failure IDs to archive those entries. Optional query parameter `severity` accepts `attention`, `routine` or `all`. In **Activity → Failed**, choose **Archived** and **Restore page** to restore entries, or include `restore: true` in the request. Archiving only changes the failure visibility flag.

## Failed and stalled downloads

A transfer is stalled when its client reports it as downloading but no data arrived for the configured time, two hours by default. Only time the monitor watched counts. Queued, paused, checking and post-processing downloads and those of an unreachable client are never stalled. SABnzbd reports waiting jobs as downloading, so only the first one in its queue can stall.

- POST `/api/v1/queue/{id}/replace` works on a failed or stalled download. It takes the job out of the client, blocks the release for 90 days and grabs the best release that passes the same checks as an unattended search. Files the client already wrote to disk stay there. Activity asks before it stops a stalled one, because the search may find nothing. NZBGet can delete files along with a job, so a stalled job is paused and a failed one stays in its history. The response has an `outcome` of `grabbed`, `none`, `unavailable` or `unconfirmed` and a `message`. A second request during an attempt returns 409. The answer to the removal is not trusted. Hamster lists the jobs again, and if the job is still there, runs again or the client is off or silent, the request fails with 409 or 502. Then no release is blocked or grabbed. An automatic attempt leaves the reason on the download and asks again after the configured wait. A replaced failure moves to **Archived**.
- GET and PUT `/api/v1/automation/recovery` hold `stallMinutes`, `autoRetry`, `maxAttempts` and `delayMinutes`. Automatic retries are off by default. They cover stalled downloads and failures of broken or incomplete releases that happen after they were switched on, never a full disk or a connection problem. Titles with a file are left alone. At most one retry runs per minute.

Every attempt is a History event with its reason. `replace_download`, `grab_next` and `block_release` in this crate offer the same steps to other features, with or without a download.

## Download automation

Each library starts in **Manual**. Choose **Assisted** in Settings → Automation to see suggestions. Preview one again to check the latest release, profile and client before confirming. **Automatic** also sends qualifying releases. Enabling it requires explicit confirmation and includes existing requests. Private saves and personal requests awaiting approval stay out of the scheduler.

A writable server with `HAMSTER_JOBS=true` checks one eligible target per minute while the monitor is running. It needs a valid administrator owner, a library request, a quality profile and a compatible client. It checks normalized title identity, release size and quality, and skips recently failed release titles for 30 days. Three failures for a target within a day suspend further attempts until the count falls. Skipped requests wait 30 minutes and suggestions wait six hours before a scheduled recheck.

Checking upgrades is optional for monitored videos. A single known file must rank below the profile cutoff, and the proposed release must improve both rank and score. Such checks run at most once per day per target. Existing files stay in place. Inspect the new download in Imports.

If Hamster cannot verify the handoff, check the client and Activity before releasing the hold. A send interrupted by a restart can be reset after 15 minutes. A reset makes that title eligible again.

Administrator endpoints use `GET` and `PUT /api/v1/automation` for revision-checked rules, and `POST` to `/api/v1/automation/preview`, `/api/v1/automation/confirm` and `/api/v1/automation/reset` for individual decisions.

### Pausing one title

An administrator can stop automatic downloads of one movie, episode, album or book. The pause belongs to the title, so it covers every release, indexer and download client and outlives restarts. It never touches a job in a download client. A title that has a file or was deleted loses its pause within a minute. Upgrades are not affected.

- GET `/api/v1/automation/pauses` lists paused titles, including those whose failure is archived.
- PUT `/api/v1/automation/pauses/{itemId}` pauses. The answer says whether a release was already being sent (`sending`) and which client still runs a job for the title (`running`). A title that is not missing returns 409.
- DELETE `/api/v1/automation/pauses/{itemId}` resumes. The usual waiting times apply again.

Scheduled searches, automatic replacement and `search-all` skip paused titles. Choosing a release, **Block and try another**, a single search and confirming a preview still work. The library searches take `skipPaused: true` to leave paused titles out, which **Find matches** sends for a selection. The answer then has `paused: true`, and a show moves on to its next missing episode.

## Missing page

These administrator endpoints use the same eligibility rules, lease and decision record as a scheduled check, in every library mode. A check started here also counts toward the scheduler's retry intervals.

- POST `/api/v1/missing/search` with `itemId` checks one title and returns a match or a reason. Confirm a match through `/api/v1/automation/confirm`.
- POST `/api/v1/missing/search-all` with 1–200 `itemIds` starts one background run. It takes at most 25 eligible titles, longest unchecked first, one at a time with a pause in between. Only libraries set to **Automatic** send matches. The others keep a suggestion for review. Titles with paused retries are left out and counted in `paused`. The run stops when no indexer answers. GET returns its progress, which does not survive a restart. Each title's result does.
- GET `/api/v1/missing/cutoff` lists followed videos whose single known file ranks below the profile cutoff.
