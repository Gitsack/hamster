import { BaseSchema } from '@adonisjs/lucid/schema'

const INDEX = 'downloads_client_external_id_active_unique'

export default class extends BaseSchema {
  async up() {
    // A queue refresh racing a grab (or another refresh) could give one client
    // job two download rows. Only one of them was ever updated; the other stayed
    // "downloading" or "importing" forever and kept its media item looking busy.
    //
    // Drop the extra rows first. Per job, keep the grab row (the one with an
    // indexer guid), then a completed one, then the oldest. Only rows created
    // within a minute of the kept row go: those are the race. A torrent grabbed
    // again later legitimately reuses its hash and its old rows stay.
    this.defer(async (db) => {
      await db.rawQuery(`
        WITH ranked AS (
          SELECT
            id,
            created_at,
            first_value(created_at) OVER w AS kept_created_at,
            row_number() OVER w AS rank
          FROM downloads
          WHERE external_id IS NOT NULL
          WINDOW w AS (
            PARTITION BY download_client_id, external_id
            ORDER BY
              (coalesce(nzb_info->>'guid', '') <> '') DESC,
              (status = 'completed') DESC,
              created_at ASC
          )
        )
        DELETE FROM downloads
        WHERE id IN (
          SELECT id FROM ranked
          WHERE rank > 1
            AND abs(extract(epoch FROM created_at - kept_created_at)) < 60
        )
      `)
    })

    // At most one live row per client job. Finished rows are left out so a
    // torrent can be grabbed again under the same hash.
    this.schema.raw(`
      CREATE UNIQUE INDEX ${INDEX}
      ON downloads (download_client_id, external_id)
      WHERE external_id IS NOT NULL
        AND status IN ('queued', 'downloading', 'paused', 'importing')
    `)
  }

  async down() {
    this.schema.raw(`DROP INDEX IF EXISTS ${INDEX}`)
  }
}
