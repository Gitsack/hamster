# Release previews

In **Formats**, test a title against all saved formats or select a quality profile to preview its verdict. Selecting a profile also exposes the score assigned to each format. An empty field means unassigned. Saving a score of zero keeps the association. Changes to a format affect every profile using it.

A format matches when all required rules and at least one optional rule pass. With no optional rules, only the required rules matter. Inverting a rule reverses its individual result.

- Resolution uses the stated line count before labels such as UHD. Source and codec check complete tokens.
- Language matches a two-letter code or `multi`. A named subtitle track alone never establishes an audio language.
- Contains, Excludes and Release group use case-insensitive Rust regular expressions. Unsupported patterns such as JavaScript lookaround and backreferences fall back to literal matching. Retest existing patterns after migration.

A name without a source, such as `1080p.x264`, keeps the quality it had before (Web, or HDTV at 720p) but loses 400 points. It ranks below every release of that quality that names its source, and still above the next quality in the profile. The reason appears under `notes`, which never reject a release.

The profile preview uses quality order, size limits when a byte count is supplied, declared attributes and assigned scores. The title alone cannot verify the actual streams or establish the original language. A preview never queues a download.

The authenticated admin API accepts `POST /api/v1/customformats/test` with `releaseTitle` and an optional `customFormatId` or `qualityProfileId`. This evaluates custom formats alone. The legacy format-only rejection threshold is below −100. For the complete profile verdict use `POST /api/v1/qualityprofiles/{id}/test` with `title`, optional `size` in bytes and optional `mediaType`. This uses the profile's minimum custom format score, which defaults to zero.
