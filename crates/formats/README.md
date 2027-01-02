# Release previews

In **Formats**, test a title against all saved formats or select a quality profile to preview its verdict. Selecting a profile also exposes the score assigned to each format. An empty field means unassigned. Saving a score of zero keeps the association. Changes to a format affect every profile using it.

A format matches when all required rules and at least one optional rule pass. With no optional rules, only the required rules matter. Inverting a rule reverses its individual result.

- Compound tags such as HDCAM, HDTS and DVDSCR mark a poor source anywhere in a name. CAM, TS, TC, SCR, R5 and LiNE only count after the title, because they are also words, a file extension and group names. A search knows the library title. This preview does not, so a name without a year is read less precisely here. TC or LiNE next to a stated WEB or Bluray source is no hint, and neither is a lone CAM after an episode number unless it is in capitals without any stated source. Clean alone marks an edited cut, not a poor source.
- Resolution uses the stated line count before labels such as UHD. Source and codec check complete tokens.
- Language matches a two-letter code or `multi`. A named subtitle track alone never establishes an audio language.
- Contains, Excludes and Release group use case-insensitive Rust regular expressions. Unsupported patterns such as JavaScript lookaround and backreferences fall back to literal matching. Retest existing patterns after migration.

The profile preview uses quality order, size limits when a byte count is supplied, declared attributes and assigned scores. The title alone cannot verify the actual streams or establish the original language. A preview never queues a download.

The authenticated admin API accepts `POST /api/v1/customformats/test` with `releaseTitle` and an optional `customFormatId` or `qualityProfileId`. This evaluates custom formats alone. The legacy format-only rejection threshold is below −100. For the complete profile verdict use `POST /api/v1/qualityprofiles/{id}/test` with `title`, optional `size` in bytes and optional `mediaType`. This uses the profile's minimum custom format score, which defaults to zero.
