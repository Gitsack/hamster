// Called only by fresh.mjs. A library share that disconnects and leaves a file in its mount
// point. Swapping folders stands in for the mount.
import assert from 'node:assert/strict'
import { mkdir, writeFile, rename, rm } from 'node:fs/promises'
import { join } from 'node:path'
import { setTimeout as sleep } from 'node:timers/promises'

export async function checkOutage(api, db, env) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Outage')
  const away = folder + '.away'
  await mkdir(folder)
  const root = await api('rootfolders', { mediaType: 'movies', path: folder, name: 'Outage' })
  const step = (after, expected) =>
    api(
      `imports/candidates?rootId=${root.id}&kind=movie` +
        (after ? '&after=' + encodeURIComponent(after) : ''),
      undefined,
      'GET',
      expected
    )
  // To the end of the folder. Servers without continued scans return one step.
  async function rest(report) {
    const files = report.files.map((file) => file.path)
    while (report.next) {
      report = await step(report.next)
      files.push(...report.files.map((file) => file.path))
    }
    return files
  }
  async function background() {
    await api(`rootfolders/${root.id}/scan`, {}, 'POST', 202)
    for (let i = 0; i < 100; i++) {
      const report = await api(`rootfolders/${root.id}/scan-status`)
      if (!report.isScanning) return report.status
      await sleep(50)
    }
    throw new Error('Background scan did not finish')
  }
  const disconnect = async () => {
    await rename(folder, away)
    await mkdir(folder)
    await writeFile(join(folder, 'Stray Harbor 2012.mkv'), 'leftover')
  }
  const reconnect = async () => {
    await rm(folder, { recursive: true })
    await rename(away, folder)
  }
  try {
    const paths = Array.from({ length: 150 }, (_, i) => `Outage film ${1000 + i}.mkv`)
    await Promise.all(paths.map((path) => writeFile(join(folder, path), 'x')))
    // A new folder without registered files can be scanned.
    assert.equal((await step()).files.length, 100)
    await db.query(
      `WITH m AS (INSERT INTO movies(title,root_folder_id,has_file,created_at)
         VALUES('Outage owned',$1,true,now()) RETURNING id)
       INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at) SELECT id,$2,1,now() FROM m`,
      [root.id, paths[0]]
    )
    const { rows } = await db.query(
      `INSERT INTO movies(title,year,root_folder_id,created_at)
       VALUES('Stray Harbor',2012,$1,now()) RETURNING id`,
      [root.id]
    )
    const first = await step()
    const healthy = await rest(first)
    assert.equal(healthy[0], paths[1])
    if (first.next) assert.deepEqual(healthy, paths.slice(1))
    assert.equal(await background(), 'completed')

    await disconnect()
    // The leftover is never offered, neither from the start nor when continuing, and
    // trying again changes nothing. Linking it by hand is refused for the same reason.
    for (let i = 0; i < 2; i++) {
      await step(undefined, 503)
      if (first.next) await step(first.next, 503)
    }
    const link = {
      source: 'Stray Harbor 2012.mkv',
      kind: 'movie',
      targetId: rows[0].id,
      rootId: root.id,
      linkInPlace: true,
    }
    await api('imports/preview', link, 'POST', 503)
    assert.equal(await background(), 'failed')

    await reconnect()
    // The same position goes on with exactly the files that were left.
    if (first.next)
      assert.deepEqual(
        [...first.files.map((file) => file.path), ...(await rest(await step(first.next)))],
        healthy
      )
    assert.deepEqual(await rest(await step()), healthy)
    assert.equal(await background(), 'completed')

    // All registered files deleted on purpose: the marker makes the rest available again.
    await rm(join(folder, paths[0]))
    await step(undefined, 503)
    await writeFile(join(folder, 'hamster-library.txt'), '')
    assert.deepEqual(await rest(await step()), healthy)
    console.log('Passed scans while a share is away' + (first.next ? ', also when continuing' : ''))
  } finally {
    await db.query(
      'DELETE FROM movie_files WHERE movie_id IN (SELECT id FROM movies WHERE root_folder_id=$1)',
      [root.id]
    )
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root.id])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root.id])
    await rm(folder, { recursive: true, force: true })
    await rm(away, { recursive: true, force: true })
  }
}
