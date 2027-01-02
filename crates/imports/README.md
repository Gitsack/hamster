# Manual library imports

Set `HAMSTER_WRITABLE=true`, `HAMSTER_DOWNLOAD_ROOT=/downloads` and `HAMSTER_MEDIA_ROOT=/media` on the Rust server. Both directories must be absolute, disjoint and free of symlinks. Use a dedicated, preferably read-only download mount. The library mount must be writable and support hard links within each destination folder. Restrict changes to those folders to trusted processes.

Downloads that Hamster requested are imported from **Activity → Queue**, see [Import from the queue](#import-from-the-queue). For any other file, open **Activity → Import** as an administrator. Select a file in the download folder or choose **Enter a path**. Choose a movie, episode, book or track with no existing file and a configured library folder. Review the file size and destination, then confirm within five minutes. Each manual preview is single-use, bound to the administrator and held in the server process.

Single-file imports keep the original filename and leave the download in place. The importer refuses existing destinations, symlinks, traversal and changes to source metadata between preview and copy. Extension checks do not validate file contents. Confirm that the download is complete and the selected entry matches the file. For season packs and albums, use **Match folder**.

Automatic imports, manual copies and season packs put episodes under the TV library root in folders such as `North Sea (2026)/Season 01/`. Hamster uses the catalog title, year and season number, omitting the year when unknown. It creates missing folders when publishing the file. Previews and **Link in place** leave folders unchanged. Other media still go directly into their configured library root.

For movies, episodes and books, a pending import in the download queue is marked complete only when the target ID matches and its output path is the imported file or a folder above it. Albums stay pending for review.

Database updates use one PostgreSQL transaction. The filesystem cannot participate in that transaction. The importer stages a hidden copy at the library root and atomically links it to the final name before committing. The root and destination must share a filesystem. After a crash or storage error, check for orphaned `.hamster-*.part` files or an unregistered copy before retrying. An existing file is never automatically replaced or removed.

## Link a file whose title is not in the library yet

Use this for files that are already in a library folder. Adding the title from Discover first would request it, and with automatic downloads on Hamster may fetch another copy before the file is linked.

Open **Activity → Import → Library folders**, scan the folder, select **Match manually** beside the file, then **Not in your library yet?** The same button is under **Download folder → Enter a path → Link in place** and beside a file under **Review → Match**. Linking a file in place also moves its pending Review record to Matched. Pick the movie, book or album, or type the details of an unlisted movie or book. For an album, also choose the track in this file. Its other files can then be matched to the remaining tracks.

The title and its file are saved together when you confirm. A cancelled or failed link saves neither. The new title is not requested, and a movie is not followed, so automation does not download or upgrade it. Titles that are already in the library keep their requests and follow settings and are never changed here. Add TV shows, audiobooks, comics and music videos the usual way.

To run the database test, point `TEST_DATABASE_URL` at a dedicated, migrated `hamster_smoke` database and run `cargo test -p hamster-imports -- --include-ignored`.

## Import from the queue

A finished download that is not in the library yet shows **Import** in **Activity → Queue**. This works for single files and for the folders SABnzbd and NZBGet create, whether or not scheduled imports are on. **Import all** goes through the list one at a time.

Inside a folder Hamster ignores samples, trailers, extras and files smaller than a twentieth of the largest one. If one file is left and neither its name nor the release name contradicts the linked title, that file is copied under the catalog title, such as `Skyline S02E03.mkv`. Otherwise nothing is copied and the row states the reason and the next step: **Choose file** for several candidates, **Match files** for packs and albums, or **Remove from queue** when the library already has a file. Removing keeps the downloaded files.

- `GET /queue/{id}/files` lists the media files of a finished download and marks the likely ones.
- `POST /queue/{id}/import` imports it. An optional `path`, relative to the download root and inside this download, picks the file. A refusal returns 409 with `error` and a `code`.
- `POST /queue/{id}/dismiss` removes the download from the queue and records it in the history.

## Match season packs and albums

Open **Activity → Import → Match folder**, or choose **Match files** on a download in the queue. Choose a finished folder relative to the download root, such as `Ordinary Days/Season 1`, then pick one series or album from the library. Pending transfers can prefill both fields. Choose the import method and select **Preview matches**.

Check each title, source and destination. The importer looks for one episode code like `S01E02` or a track title at the end of the file name. It preselects strong matches with corroborating collection names. Check uncertain matches individually and choose just one source for any duplicate target or destination. Existing library files, ambiguous matches and unsafe paths are skipped. These are filename suggestions and do not verify content. Scans use the folder limits below and show up to 100 supported files (500 for an audiobook), with up to 10,000 catalog entries per collection.

Choose **Audiobook** for a folder of audio files. All of them become numbered parts of one title in natural file name order. Choose **Comics & magazines** to match issue numbers and dates against one series.

- **Copy** is the default and keeps the original. It works across filesystems.
- **Hardlink** keeps both names on one filesystem. Both names point to the same data. Editing one changes both.
- **Move** uses a hard link, then removes the original name after each library file is registered. It requires the same filesystem and write access in the download folder. For tracked downloads, this is limited to finished SABnzbd and NZBGet transfers. Check that the selected files are idle and no longer seeding before confirming. Avoid concurrent changes to either folder. If interrupted, inspect the library and any `.hamster-*.moving` sibling before restoring a missing original name.

Use regular files with one link, unchanged for at least one minute. Only the reviewed selection is imported, with a separate transaction for each file. A failure stops the batch and leaves earlier imports in place. The matching collection download can close when all supported files are imported together and the scan is complete. Partial selections remain pending. Automatic copying takes only folders that hold one movie, episode or book.

The administrator endpoints are `GET /imports/collections` with `kind=episode` or `kind=track` and optional `q` or `id`, `POST /imports/pack/preview` with `kind`, `collection`, `folder` and `method`, and `POST /imports/pack/confirm` with the single-use preview `token` and zero-based `selected` indices. Moves require `move_sources=true` as well. Previews expire in five minutes on the same server.

## Link in place

For files already in a registered library folder, choose **Activity → Import → Enter a path → Link in place**. Set `HAMSTER_MEDIA_ROOT` and enable database writes with `HAMSTER_WRITABLE=true`. No download root or filesystem write permission is needed. Select a missing movie, episode, book or track and enter a path relative to the displayed library folder, such as `Season 1/Pilot.mkv`. Choose **Preview import**, check the resolved path and size, then choose **Confirm link**.

This mode adds a database association only. It never writes a file or creates a filesystem link. It checks the source again under a row lock before registering the file, rejects hidden or symlinked paths, and refuses duplicate registrations of the same relative path in the same root. Paths are stored exactly as they are on disk, with no length limit of their own. If a longer path is refused, the database still needs its [upgrade](../../MIGRATION.md). Use one canonical registered path per folder. Separate hard links or overlapping root registrations can represent the same file under different names. The download queue is unaffected.

## Add a whole folder

For a library folder that already holds movies, shows or both. Open **Activity → Import → Library folders → Add a folder**, choose the library folder and select **Check folder**. The check reads the folder in steps and looks up titles on TMDB. Only the title and year are sent, or the number from a tag such as `{tmdb-603}`. It changes nothing in the library.

The review lists every file. Movies need the name and year of exactly one TMDB entry. Shows need the same, and every episode shows its show, season, number and title. These files are selected. Everything else waits under **Your choice** and is left out until someone answers:

- a name without a year, with another year, or shared by several titles
- several files for one movie or episode. Only one can be chosen
- a file that holds several episodes. Choose the one it is linked to
- an episode number that is missing, comes only from the folder, or is not in the episode list. Shows that are already in the library use their own list
- followed titles with automatic upgrades on, because Hamster may download a better release once they have a file
- titles with a download running
- movies whose title and year fit an entry that Hamster only knows by its IMDb ID, usually from an IMDb list, while the IMDb ID of the match is missing. It could be another film with the same title and year. Open the entry, compare, and tick the file only if it is the same film. **Select all** does not answer this. If TMDB was away, check the folder again later: with the ID, Hamster tells the films apart itself. Without a TMDB key, this is asked for every such movie
- movies that may be in the library under another title, because the IMDb ID of the match is missing. See [below](#films-that-may-be-listed-under-another-title)

Files that are already linked, hard links to them, titles of another library folder and files that changed within the last minute are left out with the reason. Without a TMDB key only exact names and years of titles in the library match. Failed lookups can be repeated.

#### Films that may be listed under another title

An import list may have requested a film as “Papierkomet” that the folder has as “Paper Comet”. The IMDb ID tells that they are the same. If TMDB does not give the ID of a match, and the library has movies from about the same year that it knows only by their IMDb ID, Hamster cannot tell. That includes movies that have their file already, or get it while the question is open. It never guesses: such a file is left out, and **Select all** does not select it.

- **Check again** at the top of the review settles all of them at once when TMDB answers. It looks up only what is missing, stops after three failures in a row, and keeps your answers. It also looks up films that you matched by hand. A film that turns out to be in the library is linked to that entry, whatever its title. Prefer this for a large folder. The other files can be added meanwhile.
- **Match by hand** is optional. **Yes, it is …** links the file to that movie and fulfills its request. If that movie already has a file, the new one is left out and the page says so. **No, it is another film** adds a new movie. Both can be taken back until you add the files. If the folder has several files of the film, the answer covers all of them, and you still choose one.
- If TMDB answers but does not know the ID, checking again does not help. Match by hand or leave the file out.

**What TMDB confirms counts for every file of a film.** Files with different names can have the same TMDB match, and TMDB may give the IMDb ID for only one of them. That ID then applies to all, and an answer by hand cannot replace it. If you answered before and TMDB says otherwise, the review shows **TMDB contradicts your answer**, does not use the answer and leaves the file out. Select the file if TMDB is right, or **Choose another movie** if the match itself is wrong. Nothing is linked and no request changes until you add the files.

**Requests stay open and can still download.** Hamster cancels none of them, neither while the question is open nor when you answer **No**. It may download a requested movie even though its file is in the folder. The notice lists the requested movies in question, also those that share title and year with a match whose IMDb ID is missing. The confirmation repeats the warning. To prevent a download, open the movie and cancel its request.

A wrong answer can be undone with the addition. The request comes back, and a new check asks TMDB again. If a film was added twice before Hamster asked this question, undo that addition and check the folder again once TMDB answers, or cancel the request on the page of the other entry.

**Review and add** shows the library folder, its path and what will change. Each file is then linked in its own transaction. New titles are saved together with their first file and are neither requested nor followed, so automation does not look for missing episodes or better releases. Titles that were in the library keep their follow setting and every other request. If the library or the selection changed after the review, nothing is added and the page asks to look again. If a file changed or disappeared after the check, the addition pauses once and names it. **Continue** adds the others. The changed file is never linked and needs a new check.

### When the storage goes away

The storage is checked before the preview, during every step of the check, before the addition and before every file. Each file is compared with the previewed one before it is linked and again right before the change is saved. If it is no longer the same, nothing of it stays, not even a new title. Besides the registered files of the folder, at least one file of the check must still be the same file, by inode, change time and size. A leftover with the same name in the mount point does not pass. When this fails, the check or addition pauses. What was added stays, and the remaining files wait. Reconnect the share and select **Continue**. Every file is compared with the reviewed one again, and none is added twice. A server restart pauses it the same way.

If the storage is there but the entry at which the check stopped is not, the page says **Check incomplete** and names the entry. It may have been renamed or deleted, or it lies on another share that is away. Whatever is left is never taken for the rest of the folder. Select **Continue** once the entry is back, or **Check again from the start**. Nothing is added before you review a complete check.

If the files were replaced, or a share gives them new inode numbers after reconnecting, Hamster stays paused. Undo or cancel the addition and check the folder again.

#### New folders and what cannot be detected

A new folder has no registered files to recognize it by. Before the first addition Hamster asks you to confirm that its storage is connected. No marker file is needed. From the preview on, the previewed files identify the storage, so a disconnect is noticed even if the mount point holds a file with the same name, size and date.

These cases remain:

- **The share is already away when the check of a new folder starts.** The preview then shows what is in the mount point. Look at the path and the files before you confirm the storage.
- **The mount point holds a file with the path of a registered one.** A new check of a known folder can start there, because registered files are recognized by name only.
- **The share goes away in the instant between the last comparison and saving the change.** The link then points to the file you reviewed, which is back once the share is.

### Undo

Open the check under **Earlier checks** and select **Undo…**. The preview says what goes and what stays. A paused addition shows the same preview under **Undo what was added…**. Confirming it also leaves out the files that were not added yet, even if every added title stays. **Cancel this addition** needs no preview, because nothing was added. Undo removes only database records and never opens a file. New titles are removed. Titles that were there before lose the file and get their request back, so Hamster may download them again. The preview counts those. A title that anyone used or changed since stays as it is, with all its files: played, watched, saved to a watchlist, requested, followed, tagged, edited, reported, moved, downloaded or given another file. So does a title with a request that was cancelled since, because undo would open it again.

The preview gives the reason for each title that stays, and so does the page afterwards. Playback and watchlists are private, so it only says that someone played, watched or saved a title, never who or which of the three. Undo looks again right before each title goes. If someone starts or saves it meanwhile, it stays. If someone is changing it at that moment, undo waits and tries again for a few seconds, then pauses until you select **Continue**.

Undo does exactly what the summary said, or nothing. If someone continued the addition, or a title started or stopped being used after you opened the summary, the confirmation is refused, the new summary appears, and it needs a confirmation of its own. While files are being added there is nothing to confirm yet. An undo that was interrupted goes on with the titles that were confirmed. A title that was to stay stays, even if nobody uses it any more by then. If no confirmation was saved, which only drafts of this feature could leave behind, nothing more is undone until you confirm a new summary.

Undo takes turns on a title with what members do. A playback position, watched mark, saved title or request that came first is always seen by the undo, so the title stays. If the undo was first, a position or mark is not saved and the member is told: the player names the title and the place that was not saved, and a mark by hand asks to reload the page. When a mark covers several titles and one is gone, none is marked.

Saved titles and requests do not need the library, so they are kept even if the undo was first. The title is then listed as saved, or the request waits for an approval like any other for a title outside the library. Nothing is searched or downloaded before that. An approval that was opened before the undo is refused, and the request stays open.

These limits remain:

- Problem reports and tags do not take turns. Undo looks for them right before each title goes, but one added in the very instant after that may not keep the title.
- The warning described below looks for a file where it was linked. One that was moved or renamed since is not found.
- The warning is part of the web pages, except for approvals, where the server insists on it. API clients that add or request titles are not stopped. **Download options** and other searches by hand do not warn, because you pick the release yourself.
- Playback that is already running can stop once the title is gone.
- Only undo takes turns. A position saved in the very instant a file is removed in another way can be lost.

#### Wanting a title whose file is still there

After an undo the file is still in the folder, but Hamster no longer knows it. Once the title is wanted, it would be downloaded again. Being in the library is not enough for that, and following a title is not either. These steps make a movie or show wanted:

- **Approve** on a request.
- **Add** in Discover, which adds the title and requests it in one step. A show is requested with all regular seasons.
- **Request for library**, **Request season**, **Request missing** and the button of an episode on the page of a title.
- **Request** on a suggestion by an administrator.

Hamster looks at the disk at that moment, and asks first if it has a reason to:

- **Already in your folder:** the very file that was linked is there now, by inode, change time and size.
- **Maybe still in your folder:** something is in its place, but it changed since. That does not prove the title.
- **Folder could not be checked:** the file was not found, but nothing shows that the storage is connected.

If the storage is there and the file is not, or no undo ever touched the title, there is no question. For a show, only the seasons or the episode you ask for count. **Check** opens **Add a folder** with the right folder chosen. The file is linked only after you review and confirm it there. For a show, approve or request it afterwards to get only the missing episodes. **Approve anyway**, **Add anyway** or **Request anyway** makes the title wanted. If the file turns up after you accepted something less certain, Hamster asks again.

Only administrators see the warning and the paths. For API clients, `POST /requests/approve` answers 409 with `leftover`. Send its `state` back as `leftover` to approve anyway. The other steps ask `GET /imports/leftover` with `kind` (`movie` or `tv`), `id` (TMDB or library ID), and for a show `seasons` and `episode`. It changes nothing, and adding or requesting through the API works as before.

#### Import lists and folders

**Finish the folder check before you sync a list.** Look every title up, add the files and answer the questions you want to answer. Hamster only recognizes movies that it has linked. A file that is still waiting in a check, was left out or failed is unknown to a sync, so a list that contains the film requests it.

Syncing a list normally requests every new title. A movie whose file an undo left behind is added without a request, and not followed, so nothing downloads it. That holds if the file is there, if it changed, and if the storage may be away. If the storage is there and the file is not, the movie is requested as before. So is every movie that no undo touched. Shows come from a list without episodes, so nothing of them is downloaded until you request a season.

The result of that sync names these movies once, with a link to each and a button that checks the folder. Later syncs treat them as part of the library and never request them. To download one after all, open it and choose **More actions → Request for library**. If the storage was away, reconnect it and check the folder first. For a file that is really gone, the request then goes through without a question.

IMDb lists have no TMDB ID, and IMDb often uses another title. With a TMDB key, a folder check therefore saves the IMDb ID of each movie it matches, which takes one more request to TMDB per new movie. After three such lookups in a row fail or time out, the check goes on without them. An answer without an IMDb ID is no failure. **Check again**, **Continue** or a new check tries again. It stays with the check, also after an undo. A sync compares IMDb IDs with the saved ones, so a film is recognized under any title and another film with the same title and year is not held back. That needs no lookup and works while TMDB is away. A later folder check finds the entry of the list by its IMDb ID and links the file to it.

Some movies have no saved ID: they were checked before Hamster saved IDs, TMDB did not answer that lookup, or TMDB does not know the ID. Then Hamster asks TMDB, but only about list entries from about the same year as such a movie. That covers undone movies whose file may still be there, and movies from a folder check that are in the library without an IMDb ID. An entry that turns out to be in the library counts as existing: it is neither added nor requested, and its ID is saved, so later syncs need no lookup. If TMDB cannot be asked, an ID in the path still counts, such as `Ember (2016) {imdb-tt12}`. Entries that nobody can tell apart are **left for the next sync**: nothing is added, requested or downloaded for them. The result names them with the reason. Once TMDB can be reached, choose **Sync list** again. Everything else on the list is synced as usual. If TMDB answers that it does not know an ID, title and year decide, and the page says that it could be another film.

- For movies in the library, only those that a folder check linked are recognized under another title. Others without an IMDb ID, for example added by hand, are not.
- The other way round, if a list requested a film under another title first and a later folder check cannot look up its IMDb ID, the review [asks](#films-that-may-be-listed-under-another-title) instead of adding a second entry. The request from the list stays open meanwhile and can download. A film that IMDb and TMDB date more than a year apart is not noticed.
- An unrelated film from about the same year may be left for later as well. Lookups end after 20 seconds or three failures in a row, and the rest of the doubtful entries wait too.
- IMDb and TMDB may date a film more than a year apart. Without a saved ID such a film is not recognized and is requested.
- Without a TMDB key nothing is looked up or left for later. An IMDb ID from the library or the path counts, and otherwise title and year. A film with another title is then not recognized and is requested. A folder check does not ask about other titles either. If the key is removed during a review, questions about what TMDB matched before stay.
- As before, a list entry without a TMDB ID counts as existing if the library already has a movie with its title and year. With a TMDB key, that does not apply if both have an IMDb ID and these differ.

For API clients, `POST /import-lists/{id}/sync` and `sync-all` add `held` to a result: `id`, `title`, `state`, `unsure` and `folders` of each such movie. They count in `itemsAdded`. `deferred` lists `title` and `year` of each movie that was left for the next sync, and `deferredReason` says why, or is null. They count in neither `itemsAdded` nor `itemsExisting`. `GET /imports/leftover` adds `unsure` if only title and year match.

Undo itself never searches or downloads. Only a request from before the addition can lead to a download, later and if automation is on.

The administrator endpoints are `GET` and `POST /imports/folders`, `GET` and `DELETE /imports/folders/{id}`, `POST …/continue`, `PATCH …/titles/{title}` with `title`, `leaveOut`, `sameAs` (the ID of a movie from `listed`) or `unsure` to take that back (409 if TMDB confirmed another film, with `conflict` on a title whose earlier answer it contradicts), `PATCH …/files`, `POST …/add` with the reviewed `revision` and `mounted` for a new folder, and `GET` and `POST …/undo`. The preview has a `revision`, and `POST …/undo` takes it back. It answers 409 and changes nothing if the addition or its titles are no longer what that preview said, if files are being added, or if the revision is missing although something was added. Sending the same confirmation again is safe. A check covers up to 20,000 new files. Add them and check again for more.

## Find existing files

Open **Activity → Import → Library folders**, choose a registered folder under `HAMSTER_MEDIA_ROOT` and start a scan. Administrators can scan with database writes disabled. The scan lists unregistered files and suggests up to three missing entries per file from that same folder. It compares title words, movie years, author or artist names and episode numbers such as `S01E02`. Suggestions are heuristic. Review the title and path before selecting **Confirm link**. For a missed match, choose **Enter a path → Link in place** in the download folder view.

Each step visits at most 4,096 entries, collects at most 2,000 files, returns up to 100 unregistered ones and stops walking after six seconds. When more of the folder is left, the page says how far it got. **Continue scanning** adds the next files to the list. **Scan remaining** repeats these steps one after another until the end of the folder. **Stop** finishes the current step and **Resume scan** goes on from there. It also ends on an error, when a step gets no further, and when you review a match, choose another folder or leave the page. It never links anything. Every file within the depth limit can be reached, however many come before it. The list shows 100 files per page and can be filtered. Files appear in name order, folder by folder. Files added behind the current position show up on the next scan.

If the storage goes away, the step ends with an error and keeps the position: when the folder is missing, when it is empty although files are registered there, on read errors, and when a call does not return within 15 seconds. The same happens when the entry the scan stopped at can no longer be found, at the top of the folder or further down. It may have been renamed or deleted, or its share may be disconnected and have left other files behind, so whatever is there now is not taken for the rest of the folder. The page then says that the scan is incomplete. **Resume scan** repeats that step once the storage or the entry is back. **Scan again from the start** begins a new scan. **Stop** waits up to a second for a slow step, then drops it. A single entry that cannot be read, for example without permission, is skipped and named, and the scan does not end as complete. An empty folder that never had files cannot be told from a missing mount, so the page suggests checking it. The same goes for a new folder that already shows only a leftover file when the scan starts.

Folders more than 12 levels deep are not scanned, and suggestions cover up to 2,000 missing entries. The page says so when either limit applies. The scan skips hidden entries, empty files and symlinks. No changes are made during the scan.

**Match manually** keeps the list. **Back to scan results** returns to it. The background scan runs one step per folder and marks its count as partial when more is left.

`GET /imports/candidates` takes `rootId`, `kind` and optionally `after`, the `next` value of the previous response. `next` is null at the end of the folder. The server keeps no scan state. It returns 409 when the entry named by `after` is gone and 503 when the storage is not available.

## Optional automatic imports

Automatic copying defaults to off. Enable it by setting `HAMSTER_AUTO_IMPORT=true`, `HAMSTER_JOBS=true` and `HAMSTER_WRITABLE=true` together with both root variables. Use trusted download clients and a dedicated download mount. Enabling this also processes existing eligible queue records.

Each server checks up to 25 pending records per minute, rotating through them by ID. A transaction-scoped PostgreSQL advisory lock serializes automatic copies across replicas. Use consistent root mappings on all replicas. The worker only proceeds when all checks pass.

- The client reported `importing`, exactly 100% progress, zero remaining bytes, no error and a completion timestamp at least one minute old.
- The row identifies one movie, episode or book. Its media type and parent show, if present, must agree. Another queued, active, paused or importing row with the same target or output path blocks the import.
- The output is a nonempty regular file under the download root with one hard link and a modification time at least one minute old, or a folder in which [one such file](#import-from-the-queue) is left after ignoring samples and extras. Symlinks, hidden paths, missing paths, albums, releases, show-only references and tracks remain available for manual review.
- The filename has a supported extension and matches the linked catalog record after case and separator normalization. Movies require the title and year when known, episodes require the show name and a two-digit season and episode such as `Skyline.S01E02.mkv`, and books require the title optionally preceded by the author. Extra release tags and sample, trailer, partial or incomplete markers block automatic import.
- The destination is absent, belongs to the correct library root and has no existing file record. Neither upgrades nor replacements are attempted.

The worker skips a library folder whose storage is stalled, unreadable or apparently not mounted and tries again on a later pass. Manual imports, **Link in place** and the scan under **Library folders** are refused with the reason, so a scan never offers files left in a mount point. Try again once the share is back. This includes a folder in which none of the registered files can be found, for example after renaming all of them outside Hamster. See [Library on a NAS](../../README.md#library-on-a-nas).

The worker copies the original into a staging file, rechecks source identity and queue state, and uses the same no-overwrite publication and database transaction as manual copying. It never removes the download. Unmatched records stay pending. These checks rely on the client’s completion report and catalog IDs and do not inspect the actual media content.

## Background scans and completed transfers

**Check in background** scans the selected registered root and **Check all folders** queues up to 100 roots. They update `scan_status` and `last_scanned_at` on each root. Counts are temporary summaries held by the server process. Use **Scan folder** to see current suggestions. Scans never attach guessed files or create new catalog titles.

The **Download folder** view lists up to 200 media files under `HAMSTER_DOWNLOAD_ROOT`. It excludes known output paths and their children, hidden files, symlinks, common incomplete folders and unpacking folders. A file appearing here does not guarantee its transfer has finished. Verify any file before manual import.

**Check clients** polls active tracked jobs. It does not retrieve the entire client history. The queue's **Import** action enforces the worker's eligibility checks even when scheduled imports are off. Failed transfers and ambiguous matches stay untouched.

## Removing a library file

In **Files**, open the menu next to a file and choose **Remove file**. **Remove from Hamster** keeps the file on disk. The title, monitoring preferences and requests stay in the library. Availability reflects the remaining files. A track can be removed individually. Reconnecting a file through **Link in place** creates a new record and ID, so history and technical metadata may change.

For permanent deletion, an administrator with writes enabled must also check **Also permanently delete from disk**, review the selected path and confirm **Delete permanently**. The server requires a registered media root under `HAMSTER_MEDIA_ROOT`. It checks file identity, size, ownership and competing references, and rejects symlinks, hard links and protected versions. Use trusted folders where other processes cannot replace files during removal.

- `POST /files/removal/detach` takes the section, item ID, episode ID for TV and selected file IDs and paths. It changes library records only.
- `POST /files/removal/preview` checks the same selection for disk deletion and returns a single-use token scoped to the current administrator for five minutes. For an alternate copy, use section `versions` and the copy ID.
- `POST /files/removal/confirm` requires the token and `confirm` set to `delete`. Hamster rechecks the selection and temporarily renames the files to unique `.hamster-*.deleting` siblings before committing the database changes. If staging or commit fails, it attempts to restore the original names without overwriting existing files. After commit, Hamster deletes the staged files. Filesystem changes and database commits cannot be atomic together. After a crash or cleanup error, check the server logs and library records before restoring or deleting any leftover siblings.

The four DELETE endpoints require a JSON body containing `mode` set to `unlink` and `fileIds` listing every current file ID for that entry. A stale selection is rejected. **Sync library availability** recomputes availability flags from saved records for the whole catalog. It does not check the disk or change file links. Downloads marked `manualImportOnly` never pass the automatic or queue single-file import checks.

## TV show removal and season requests

In show details, **Remove from library** removes the series and its episodes for everyone. **Unrequest season** clears only the chosen season’s requests. Episode listings and existing files stay in place. Both dialogs keep files on disk by default. Active downloads must finish or be cancelled in Activity first.

An administrator can request a five-minute review with `POST /tvshows/{id}/removal/preview`. Send `deleteFiles` as a boolean and include `seasonNumber` for one season, including 0 for specials. Omitting the number selects the whole show. Review the returned file list before sending `token` and the matching `confirm` value of `keep` or `delete` to `POST /tvshows/{id}/removal/confirm`. Changing the disk option requires a fresh review. The server verifies the episode and file selection again. Disk deletion uses the same staging and recovery process as single-file removal and leaves unlisted files and folders alone.

## Recoverable download cleanup

Under **Activity → Import → Completed downloads**, an administrator with writes enabled can review up to 100 recent completed SABnzbd or NZBGet transfers. Select **Compare** to check a single movie, episode or book download against its only linked library copy. The files must have matching names, sizes and contents. Incomplete jobs, conflicting queue paths, directories, symlinks, hardlinks, renamed copies, torrents and albums are excluded. Both the transfer completion and source modification must be at least one minute old.

`POST /files/cleanup-completed` accepts `{}` to list candidates, `{id}` for a byte comparison and `{id,token}` to confirm within five minutes on the same server. Confirmation checks the queue, library records and both file identities again. **Move to trash** atomically renames the original to `.hamster-<download UUID>.trash` in the same folder without replacing an existing entry. This preserves disk usage and history. Nothing purges the trash. To restore, rename that hidden file to the original path shown in the UI and retained in download history, after checking the original name is free. As with imports, only use trusted directories where other processes cannot replace entries during a rename.
