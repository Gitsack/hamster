import { BaseSchema } from '@adonisjs/lucid/schema'

// Anime, audiobooks, comics, manga, magazines and music videos reuse the TV,
// book and movie tables. Keep in sync with rust/crates/server/src/media-formats.sql.
export default class extends BaseSchema {
  async up() {
    this.schema.raw(`
      ALTER TABLE authors ADD COLUMN kind varchar(16) NOT NULL DEFAULT 'author'
        CONSTRAINT authors_kind_check CHECK (kind IN ('author', 'comic', 'manga', 'magazine'));
      ALTER TABLE authors ADD COLUMN external_id varchar(255);
      CREATE UNIQUE INDEX authors_external_id_unique ON authors (external_id) WHERE external_id IS NOT NULL;
      ALTER TABLE books ADD COLUMN kind varchar(16) NOT NULL DEFAULT 'ebook'
        CONSTRAINT books_kind_check CHECK (kind IN ('ebook', 'audiobook', 'comic', 'manga', 'magazine'));
      ALTER TABLE books ADD COLUMN issue varchar(32);
      ALTER TABLE books ADD COLUMN narrator varchar(255);
      ALTER TABLE books ADD COLUMN duration_minutes integer;
      CREATE UNIQUE INDEX books_author_issue_unique ON books (author_id, issue) WHERE issue IS NOT NULL;
      ALTER TABLE book_files ADD COLUMN part_number integer;
      ALTER TABLE movies ADD COLUMN kind varchar(16) NOT NULL DEFAULT 'movie'
        CONSTRAINT movies_kind_check CHECK (kind IN ('movie', 'music_video'));
      ALTER TABLE movies ADD COLUMN artist_name varchar(255);
      ALTER TABLE movies ADD COLUMN musicbrainz_id varchar(64);
      UPDATE tv_shows SET series_type = 'anime'
        WHERE coalesce(series_type, 'standard') = 'standard' AND original_language = 'ja'
          AND genres::text ILIKE '%animation%';
    `)
  }

  async down() {
    this.schema.raw(`
      ALTER TABLE movies DROP COLUMN kind, DROP COLUMN artist_name, DROP COLUMN musicbrainz_id;
      ALTER TABLE book_files DROP COLUMN part_number;
      ALTER TABLE books DROP COLUMN kind, DROP COLUMN issue, DROP COLUMN narrator, DROP COLUMN duration_minutes;
      ALTER TABLE authors DROP COLUMN kind, DROP COLUMN external_id;
    `)
  }
}
