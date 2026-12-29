import assert from 'node:assert/strict'

const tables = ['movie_files', 'episode_files', 'book_files', 'media_versions']

/**
 * The migration that removes the 255-character limit on stored paths is optional: every mode
 * starts without it, but linking a longer path is refused. Once a build has that migration,
 * --check must mention it. A build without it must not promise anything.
 * Expects a migrated database and leaves it that way.
 */
export async function checkPathLimits(db, run) {
  const types = async () =>
    (
      await db.query(
        `SELECT format_type(atttypid,atttypmod) AS type FROM unnest($1::text[]) t
         JOIN pg_attribute ON attrelid=to_regclass('public.'||t) AND attname='relative_path'`,
        [tables]
      )
    ).rows.map((row) => row.type)
  const check = () => {
    const { stdout, stderr } = run('--check', 0)
    assert.equal(stdout, 'Hamster schema compatible\n', 'Old path limits do not stop a writable server')
    return stderr
  }
  const current = await types()
  assert.equal(current.length, tables.length)
  assert.equal(check(), '')
  if (current.every((type) => type === 'character varying(255)')) {
    console.log('Skipped the path limit warning: this build has no long-path migration')
    return
  }
  assert.deepEqual(current, tables.map(() => 'text'))
  for (const table of tables) {
    await db.query(`ALTER TABLE ${table} ALTER COLUMN relative_path TYPE varchar(255)`)
    const message = check()
    assert.match(
      message,
      /optional.*255 characters.*--migrate with HAMSTER_WRITABLE=true/i,
      `--check must mention the old path limit of ${table}. Add it to the optional improvements in upgrade.rs.`
    )
    assert.doesNotMatch(message, /Missing:/, 'The path limit is optional, not required')
    run('--migrate', 0)
    assert.deepEqual(await types(), current)
    assert.equal(check(), '')
  }
  console.log('Passed the optional path limit warning')
}
