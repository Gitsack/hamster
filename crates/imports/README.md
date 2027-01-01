# Manual library imports

Set `HAMSTER_WRITABLE=true`, `HAMSTER_DOWNLOAD_ROOT=/downloads` and `HAMSTER_MEDIA_ROOT=/media` on the Rust server. Both directories must be absolute, disjoint and free of symlinks. Use a dedicated, preferably read-only download mount. The library mount must be writable and support hard links within each destination folder. Restrict changes to those folders to trusted processes.

Downloads that Hamster requested are imported from **Activity → Queue**, see [Import from the queue](#import-from-the-queue). For any other file, open **Activity → Import** as an administrator. Select a file in the download folder or choose **Enter a path**. Choose a movie, episode, book or track with no existing file and a configured library folder. Review the file size and destination, then confirm within five minutes. Each manual preview is single-use, bound to the administrator and held in the server process.

Single-file imports keep the original filename and leave the download in place. The importer refuses existing destinations, symlinks, traversal and changes to source metadata between preview and copy. Extension checks do not validate file contents. Confirm that the download is complete and the selected entry matches the file. For season packs and albums, use **Match folder**.

Automatic imports, manual copies and season packs put episodes under the TV library root in folders such as `North Sea (2026)/Season 01/`. Hamster uses the catalog title, year and season number, omitting the year when unknown. It creates missing folders when publishing the file. Previews and **Link in place** leave folders unchanged. Other media still go directly into their configured library root.

For movies, episodes and books, a pending import in the download queue is marked complete only when the target ID matches and its output path is the imported file or a folder above it. Albums stay pending for review.

Database updates use one PostgreSQL transaction. The filesystem cannot participate in that transaction. The importer stages a hidden copy at the library root and atomically links it to the final name before committing. The root and destination must share a filesystem. After a crash or storage error, check for orphaned `.hamster-*.part` files or an unregistered copy before retrying. An existing file is never automatically replaced or removed.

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

This mode adds a database association only. It never writes a file or creates a filesystem link. It checks the source again under a row lock before registering the file, rejects hidden or symlinked paths, and refuses duplicate registrations of the same relative path in the same root. Use one canonical registered path per folder. Separate hard links or overlapping root registrations can represent the same file under different names. The download queue is unaffected.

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

The worker skips a library folder whose storage is stalled, unreadable or apparently not mounted and tries again on a later pass. Manual imports are refused with the reason. See [Library on a NAS](../../README.md#library-on-a-nas).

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
