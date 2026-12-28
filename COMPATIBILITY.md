# Moving a library to Hamster 2.x

Keep the original service as a rollback option. First run the Rust server on a migrated Hamster 1.46.0 database copy. Mount the corresponding paths read-only. Verify users, roots, requests, item counts, historical downloads and playback. Compare a sample of each client integration. A successful route audit alone cannot establish compatibility.

## Dashboard and library

| Area | Rust behavior |
| --- | --- |
| Dashboard | Customize the order and visibility of the media rows. Tonight ranks on-disk movies using genre feedback, ratings and a daily shuffle. Coming soon looks ahead 30 days across the catalog. The download count opens transfers from any page outside Activity. |
| Navigation | Dashboard, Library, Watchlist, Calendar, Search and Activity are the six main destinations. Settings opens a separate grouped sidebar. Select your name to open Profile and choose a display mode for this browser. Sign out sits beside your name. |
| Streaming | Choose services and a region in Profile or Settings → Discovery. Movie and TV entries look up visible titles in batches. Details show service links where available. The server caches regional availability for up to 15 minutes and filters it for each account. |
| Settings | Press ⌘K or Ctrl+K to search library titles, creators, transfers and pages. Administrators can explicitly start a provider search. Typing in the finder only searches Hamster. Settings → Storage shows logical sizes, shared device capacity and estimates based on 30 days of additions. Multiple copies and video conversion suggestions need review. Check cover links on demand in the browser in batches of 32. |
| System | Health links to storage and download issues. Tasks separates the active download monitor from legacy history. Search archives under Backups. |
| Calendar | Filter month and agenda views by media and file availability. Use the day panel to step between release dates and preview trailers. iCal exports the month with the current Include unrequested setting. Display filters do not narrow the export. |
| Activity | Activity groups stalled imports, errors and unreachable clients from the last sync. Search failures across pages by title, release, client or error. Bulk archive and restore apply to the displayed page. Open a title’s History to inspect its events. History also supports full-log search, event filters and seven-day totals. Imports includes folder scans, client browsing and unmatched file review. |
| Search | Administrators have provider search and direct indexer search. Members can search the shared library. MusicBrainz track lookup lives in Search → Music → Tracks. Some indexer metadata from 1.x remains unavailable. |
| Explore | Choose genre, year, rating, language, runtime, region, service and sort order together. Save a search on this device to rerun it later. Discovery mix combines available TMDB, personal, Simkl and JustWatch results. Surprise me opens a preview. Select cast or director names to explore credits, or open a collection to filter for missing movies. Credit pages show up to 120 results. |
| Details | Search results and suggestions open a details sheet. Browse adjacent titles in the current shelf, results or filtered library with the previous and next buttons or the left and right arrow keys. Download options and Add to library are separate actions. TV shows open one season at a time with search across seasons. Expand Files to see paths, download a movie or manage alternate copies. The three-dot menu includes Follow, metadata, episode management and Find releases for titles already on disk. |
| TV guide | Select a season poster or jump to an episode by number. Administrators can refresh a season from TMDB and request missing episodes. Follow future checks the latest two regular seasons roughly twice daily with jobs enabled and requests newly aired episodes starting on the day you enabled the option. Monitoring for upgrades is independent. |
| Playback | A writable server syncs recent positions between sessions of the same account. Read-only mode uses local history. The queue stays on the device. |
| For you | Uses existing recommendation pools and preferences. Swipe left to skip, right to request, or use ↑ to save. Undo a skip or save. Opening a streaming offer changes the next skip on that title to a save. Customize picks changes the media mix and mode. |
| Video cards | Starting a match looks up TMDB details and streaming offers for the current and next picks. Inline trailers use YouTube’s privacy-enhanced player. Reduced motion and data saver use manual playback. The deck works without a video. |
| Requests | A private save becomes visible to administrators when requested. Each member can request a season or all regular seasons and optionally share their display name. Admin review groups votes by title and season. Approving a new video verifies TMDB metadata and uses compatible library defaults. Verify creators in Search for new albums and books. Availability alerts appear in the app and dismiss on this device. |
| Library | Music has Albums, Artists and Tracks with consistent local search and saved sort choices. The library also includes book files and a combined Missing page. Combine filters and use Pick for me to open one matching title. The artwork filter checks for a catalog image URL. A shortcut beside the title opens the transfer, finds releases, downloads the book or previews a trailer when applicable. Common dashboard, library, item, settings, activity and search bookmarks redirect into the new client. |

Refresh explicitly rebuilds the selected feeds and can send a recent saved or requested TMDB ID to personalize suggestions. The original background refill, multi-source ranking and full service health monitor remain different. Read-only mode provides list browsing.

## What changes

| Area | Rust behavior |
| --- | --- |
| HTTP clients | The API prefix remains `/api/v1`. The built-in web client uses same-origin cookies. Send `X-Hamster: 1` on cookie and local network changes. Writable servers persist browser and bearer sessions in PostgreSQL. Catalog API keys cannot perform administrative actions. |
| Household access | Select a member under Account. The member signs in once and enrolls a browser. Enrollment survives restarts. The Rust `/settings/local-access` endpoint still manages enrollment only. |
| Local network | The saved 1.x `localAccess` policy works again. Manage it under Users & access or `/settings/network-access`. Local requests receive no token. Check proxy forwarding before upgrading. |
| Library changes | Administrator writes require `HAMSTER_WRITABLE=true`. Shared requests and personal watchlists are separate. Clearing a request keeps the catalog entry. Unrequest season clears the requests for that season while retaining its episode list. Remove from library on a TV show removes the series, seasons and episodes. These actions and Remove file keep files on disk by default. Permanent deletion requires a checked option, server preview and explicit confirmation. See [file removal](crates/imports/README.md#removing-a-library-file). |
| Search and downloads | [Manual release previews](crates/search/README.md) require confirmation. With writes and jobs enabled, administrators can opt into assisted checks or automatic dispatch per library. Video upgrades keep the original file and require manual import. RSS scheduling and individual song downloads on album creation are unavailable. |
| Imports | Review season and album matches before copying, hardlinking or moving files. Moves need explicit confirmation. Optional background imports handle eligible single files only. Read the [import and cleanup rules](crates/imports/README.md) first. |
| More formats | Audiobooks, comics, manga and magazines use the book endpoints and music videos use the movie endpoints. A `kind` field tells them apart. Clients that expect only ebooks and films should filter by `kind`. See [how each format works](crates/editions/README.md). |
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
