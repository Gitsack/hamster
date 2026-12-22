# Moving a library to the Rust alpha

Keep the original service as a rollback option. First run the Rust server on a migrated Hamster 1.46.0 database copy. Mount the corresponding paths read-only. Verify users, roots, requests, item counts, historical downloads and playback. Compare a sample of each client integration. A successful route audit alone cannot establish compatibility.

## Dashboard and library

The original dashboard, status panel, For You deck and library sort options in `inertia/` are the reference for these features.

| Area | Rust behavior |
| --- | --- |
| Dashboard | Start matching, queue progress, library counts, service warnings and a row of recent imports. Open a transfer from the dashboard or the header download count to see just that job in Activity. |
| Navigation | Dashboard, Library, Watchlist, Calendar, Search and Activity are the six main destinations. Settings opens a separate grouped sidebar. Select your name to open Profile and choose a display mode for this browser. Sign out sits beside your name. |
| Streaming | Choose services and a region in Profile or Settings → Discovery. Movie and TV entries look up visible titles in batches. Details show service links where available. The server caches regional availability for up to 15 minutes and filters it for each account. |
| Settings | Administrators can use ⌘K or Ctrl+K to find settings and pages. The overview lists configuration counts, storage health and recent delivery failures. Show issues narrows the list. Test saved clients and direct indexers from their rows. Tests contact the configured service only when selected. |
| System | Health links to storage and download issues. Tasks separates the active download monitor from legacy history. Search archives under Backups. |
| Calendar | Filter month and agenda views by media and file availability. Use the day panel to step between release dates and preview trailers. iCal exports the month with the current Include unrequested setting. Display filters do not narrow the export. |
| Activity | Activity groups stalled imports, errors and unreachable clients from the last sync. Search failures across pages by title, release, client or error. Bulk archive and restore apply to the displayed page. Open a title’s History to inspect its events. History also supports full-log search, event filters and seven-day totals. Imports includes folder scans, client browsing and unmatched file review. |
| Search | Administrators have provider search and direct indexer search. Members can search the shared library. MusicBrainz track lookup lives in Search → Music → Tracks. Some indexer metadata from 1.x remains unavailable. |
| Explore | With an empty search, movies and TV show horizontal suggestion rows, genre filters and full category pages. The server uses TMDB and the configured Simkl and JustWatch feeds. Optional feeds are cached for up to 15 minutes. Hide library titles to browse new options. Use the clapperboard to load a trailer on demand or the bookmark to save a title without requesting it. |
| Details | Search results and suggestions open a details sheet. Browse adjacent titles in the current shelf, results or filtered library with the previous and next buttons or the left and right arrow keys. Download options and Add to library are separate actions. TV shows open one season at a time with search across seasons. Expand Files to see paths, download a movie or manage alternate copies. The three-dot menu includes Follow, metadata, episode management and Find releases for titles already on disk. |
| For you | Uses existing recommendation pools and preferences. Swipe left to skip, right to request, or use ↑ to save. Undo a skip or save. Opening a streaming offer changes the next skip on that title to a save. Customize picks changes the media mix and mode. |
| Video cards | Starting a match looks up TMDB details and streaming offers for the current and next picks. Inline trailers use YouTube’s privacy-enhanced player. Reduced motion and data saver use manual playback. The deck works without a video. |
| Requests | Members submit personal requests for review. Administrators add to the library using saved defaults. TV requests select season one. Download searches remain separate. |
| Library | Music has Albums, Artists and Tracks with consistent local search and saved sort choices. The library also includes book files and a combined Missing page. Combine filters and use Pick for me to open one matching title. The artwork filter checks for a catalog image URL. A shortcut beside the title opens the transfer, finds releases, downloads the book or previews a trailer when applicable. Common dashboard, library, item, settings, activity and search bookmarks redirect into the new client. |

Refresh explicitly rebuilds the selected feeds and can send a recent saved or requested TMDB ID to personalize suggestions. The original background refill, multi-source ranking and full service health monitor remain different. Read-only mode provides list browsing.

## What changes

| Area | Rust behavior |
| --- | --- |
| HTTP clients | The API prefix remains `/api/v1`. The built-in web client uses same-origin cookies. Send `X-Hamster: 1` on cookie-authenticated changes. Bearer sessions are process-local. Catalog API keys cannot perform administrative actions. |
| Household access | Select a member under Account. The member signs in once and enrolls a browser. Server restarts revoke sessions. Previously configured IP-based sign-in stays disabled. |
| Library changes | Administrator writes require `HAMSTER_WRITABLE=true`. Shared requests and personal watchlists are separate. Clearing a request keeps the catalog entry. Unrequest season clears the requests for that season while retaining its episode list. Remove from library on a TV show removes the series, seasons and episodes. These actions and Remove file keep files on disk by default. Permanent deletion requires a checked option, server preview and explicit confirmation. See [file removal](crates/imports/README.md#removing-a-library-file). |
| Search and downloads | Request flags do not trigger immediate downloads. Review the [release preview](crates/search/README.md) before confirming. Bulk automatic upgrades, RSS scheduling and individual song downloads on album creation are unavailable. |
| Imports | Choose between copying, linking and reviewing scan suggestions. Optional background imports handle eligible single files only. Read the [import and cleanup rules](crates/imports/README.md) first. |
| Versions | Administrators generate alternate movies and episodes in small batches. Promotion swaps file references. Review interrupted jobs manually. |
| Queue | Filter transfers by title, release, client or status and sort by progress, ETA or title. Batch pause and resume require confirmation and apply to eligible matches only. Commands run in sequence and stop at the first error. Archiving failures is reversible. Deduplication pauses an explicitly selected duplicate. A preview is required for requested-item searches. |
| Background tasks | The download monitor can be controlled from System. Legacy task rows are shown for inspection. The server does not run the complete original schedule. |
| Notifications and providers | Explicit tests contact configured services. Automatic HTTP delivery covers grab, completed download and import events. SMTP is unsupported. IMDb export and unofficial JustWatch links may change. Simkl uses manual sync. |
| Recovery | Archives contain credentials. Restrict access. [Restore a copy](crates/system/README.md) targets a separate empty database only. |

## Switch and roll back

1. Stop other workers before enabling any queue polling or imports. Keep a database snapshot and filesystem backup together.
2. Start a single writable instance with jobs, automatic imports and notifications off. Verify a small import from a disposable download folder. Review the database record, file and playback.
3. Enable one integration at a time. Audit all queued transfers before enabling automatic imports. A pre-existing transfer may qualify immediately.
4. To roll back, stop the Rust instance, reconcile new downloads, file renames and created copies, and restore the paired snapshot to an isolated destination. Verify its contents before starting the original service. Switching to an old snapshot can discard newer changes.
