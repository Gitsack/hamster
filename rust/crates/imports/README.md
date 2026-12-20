# Manual library imports

Set `HAMSTER_WRITABLE=true`, `HAMSTER_DOWNLOAD_ROOT=/downloads` and `HAMSTER_MEDIA_ROOT=/media` on the Rust server. Both directories must be absolute, disjoint and free of symlinks. Use a dedicated, preferably read-only download mount. The library mount must be writable and support hard links within each destination folder. Restrict changes to those folders to trusted processes.

As an administrator, open **Library tools → Imports**. Select a finished download or type its relative path. If a client reported a directory, append the file name. Choose a movie, episode, book or track with no existing file and a configured library folder. Review the file size and destination, then confirm within five minutes. Each manual preview is single-use, bound to the administrator and held in the server process.

The importer copies one file at a time to the entry’s existing root folder using its original basename. It leaves the source in place and refuses existing destinations, symlinks, traversal and changes to source metadata between preview and copy. Extension checks do not validate file contents. Confirm that the download is complete and the selected entry matches the file. Manual imports do not rename, replace or recursively import files.

For movies, episodes and books, a pending import in the download queue is marked complete only when both the exact output path and the target ID match. Directory downloads and albums may contain multiple files and remain pending for review.

Database updates use one PostgreSQL transaction. The filesystem cannot participate in that transaction. The importer stages a hidden copy in the destination and atomically links it to the final name before committing. After a crash or storage error, check for orphaned `.hamster-*.part` files or an unregistered copy before retrying. An existing file is never automatically replaced or removed.

To run the database test, point `TEST_DATABASE_URL` at a dedicated, migrated `hamster_smoke` database and run `cargo test -p hamster-imports -- --include-ignored`.

## Link in place

For files already in a registered library folder, choose **Choose a file → Link in place**. Set `HAMSTER_MEDIA_ROOT` and enable database writes with `HAMSTER_WRITABLE=true`. No download root or filesystem write permission is needed. Select a missing movie, episode, book or track and enter a path relative to the displayed library folder, such as `Season 1/Pilot.mkv`. Choose **Preview import**, check the resolved path and size, then choose **Confirm link**.

This mode adds a database association only. It never writes a file or creates a filesystem link. It checks the source again under a row lock before registering the file, rejects hidden or symlinked paths, and refuses duplicate registrations of the same relative path in the same root. Use one canonical registered path per folder. Separate hard links or overlapping root registrations can represent the same file under different names. The download queue is unaffected.

## Find existing files

Open **Imports → Scan a folder**, choose a registered folder under `HAMSTER_MEDIA_ROOT` and start a scan. Administrators can scan with database writes disabled. The scan lists unregistered files and suggests up to three missing entries per file from that same folder. It compares title words, movie years, author or artist names and episode numbers such as `S01E02`. Suggestions are heuristic. Review the title and path before selecting **Confirm link**. For a missed match, choose **Choose a file → Link in place** to enter a path manually.

Each scan visits at most 4,096 entries, descends up to 12 directory levels, collects at most 2,000 files, compares up to 2,000 missing entries and returns the first 100 unregistered files from those results. It stops walking after six seconds and marks limited results as partial. It skips hidden entries, empty files and symlinks. No changes are made during the scan.

## Optional automatic imports

Automatic copying defaults to off. Enable it by setting `HAMSTER_AUTO_IMPORT=true`, `HAMSTER_JOBS=true` and `HAMSTER_WRITABLE=true` together with both root variables. Use trusted download clients and a dedicated download mount. Enabling this also processes existing eligible queue records.

Each server checks up to 25 pending records per minute, rotating through them by ID. A transaction-scoped PostgreSQL advisory lock serializes automatic copies across replicas. Use consistent root mappings on all replicas. The worker only proceeds when all checks pass.

- The client reported `importing`, exactly 100% progress, zero remaining bytes, no error and a completion timestamp at least one minute old.
- The row identifies one movie, episode or book. Its media type and parent show, if present, must agree. Another queued, active, paused or importing row with the same target or output path blocks the import.
- The output is a single, nonempty regular file under the download root with one hard link and a modification time at least one minute old. Directories, symlinks, hidden paths, missing paths, albums, releases, show-only references and tracks remain available for manual review.
- The filename has a supported extension and matches the linked catalog record after case and separator normalization. Movies require the title and year when known, episodes require the show name and a two-digit season and episode such as `Skyline.S01E02.mkv`, and books require the title optionally preceded by the author. Extra release tags and sample, trailer, partial or incomplete markers block automatic import.
- The destination is absent, belongs to the correct library root and has no existing file record. Neither upgrades nor replacements are attempted.

The worker copies the original into a staging file, rechecks source identity and queue state, and uses the same no-overwrite publication and database transaction as manual copying. It never removes the download. Unmatched records stay pending. These checks rely on the client’s completion report and catalog IDs and do not inspect the actual media content.
