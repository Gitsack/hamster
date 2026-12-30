// Called only by fresh.mjs. Walks invented nested folders that exceed the limits of one scan.
import assert from 'node:assert/strict'
import { chmod, mkdir, writeFile, rename, rm, rmdir, symlink } from 'node:fs/promises'
import { join } from 'node:path'

const two = (n) => String(n).padStart(2, '0')

export async function checkFolderScan(api, db, env, viewer) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'Long shelf')
  await mkdir(folder)
  const root = await api('rootfolders', {
    mediaType: 'movies',
    path: folder,
    name: 'Long shelf',
  })
  try {
    // 47 folders of 50 films, two levels down: 2,350 files.
    const paths = []
    for (let i = 0; i < 47; i++) {
      const box = `Shelf ${two(i % 7)}/Box ${two(i)}`
      await mkdir(join(folder, box), { recursive: true })
      for (let j = 0; j < 50; j++) paths.push(`${box}/Invented ${two(i)}${two(j)}.mkv`)
    }
    paths.push('Zenith Harbor (2011)/Zenith Harbor.2011.mkv')
    await mkdir(join(folder, 'Zenith Harbor (2011)'))
    await Promise.all(paths.map((path) => writeFile(join(folder, path), 'x')))
    await symlink(folder, join(folder, 'Again'))
    paths.sort()
    const late = paths.at(-1)

    const page = (after, session, expected) =>
      api(
        `imports/candidates?rootId=${root.id}&kind=movie` +
          (after == null ? '' : '&after=' + encodeURIComponent(after)),
        undefined,
        'GET',
        expected,
        session
      )
    async function walk(after) {
      const seen = []
      const total = { requests: 0, registered: 0 }
      do {
        const report = await page(after)
        total.requests++
        total.registered += report.registered
        assert.ok(report.files.length <= 100)
        assert.equal(report.skipped, 0)
        assert.equal(report.truncated, report.next != null)
        seen.push(...report.files)
        assert.ok(report.next == null || after == null || report.next > after)
        after = report.next
        assert.ok(total.requests < 60, 'The scan must end')
      } while (after != null)
      return { ...total, seen }
    }

    const { id } = await api(
      'discovery',
      {
        kind: 'movies',
        rootFolderId: root.id,
        title: 'Zenith Harbor',
        year: 2011,
      },
      'POST',
      201
    )
    const all = await walk()
    assert.deepEqual(
      all.seen.map((file) => file.path),
      paths
    )
    assert.equal(all.registered, 0)
    assert.equal(all.requests, 24)
    // A late file is suggested exactly like an early one.
    assert.deepEqual(
      all.seen.at(-1).matches.map((match) => match.id),
      [id]
    )

    // The position is only compared with names on disk. It never opens a path.
    for (const outside of ['../../etc', '/etc/passwd', '..', ''])
      await page(outside, undefined, 409)
    await page(late, viewer.token, 403)

    // A share that goes away during a scan is an error, never the end of the folder.
    // After it is back, the same position finds exactly the remaining files.
    const position = paths[299]
    const away = folder + '.away'
    const rest300 = async () => (await walk(position)).seen.map((file) => file.path)
    await rename(folder, away)
    await page(position, undefined, 503)
    await mkdir(folder)
    await page(position, undefined, 409)
    await rmdir(folder)
    await rename(away, folder)
    assert.deepEqual(await rest300(), paths.slice(300))
    // The same for a share mounted inside the library folder.
    const shelf = join(folder, position.split('/')[0])
    await rename(shelf, away)
    await mkdir(shelf)
    await page(position, undefined, 409)
    await rmdir(shelf)
    await page(position, undefined, 409)
    await rename(away, shelf)
    // A folder without permission is named. The others are still scanned.
    if (process.getuid() !== 0) {
      await chmod(shelf, 0)
      const denied = await page(position)
      assert.deepEqual([denied.skipped, denied.unreadable], [1, [position.split('/')[0]]])
      assert.equal(denied.files.length, 100)
      await chmod(shelf, 0o755)
    }
    assert.deepEqual(await rest300(), paths.slice(300))

    // More than 2,000 registered files in front must not hide the rest.
    await db.query(
      `INSERT INTO movies(id,title,root_folder_id,has_file,created_at)
       VALUES (gen_random_uuid(),'Invented shelf',$1,true,now())`,
      [root.id]
    )
    await db.query(
      `INSERT INTO movie_files(movie_id,relative_path,size_bytes,created_at)
       SELECT m.id,p,1,now() FROM movies m, unnest($2::text[]) p
       WHERE m.root_folder_id=$1 AND m.title='Invented shelf'`,
      [root.id, paths.slice(0, 2200)]
    )
    const rest = await walk()
    assert.deepEqual(
      rest.seen.map((file) => file.path),
      paths.slice(2200)
    )
    assert.equal(rest.registered, 2200)

    // Link the last file of the folder through the normal review.
    const plan = await api('imports/preview', {
      source: late,
      kind: 'movie',
      targetId: id,
      rootId: root.id,
      linkInPlace: true,
    })
    await api('imports/confirm', { token: plan.token })
    // With registered files, an empty folder is suspicious on the first step already.
    await rename(folder, away)
    await mkdir(folder)
    await page(undefined, undefined, 503)
    await page(position, undefined, 503)
    await rmdir(folder)
    await rename(away, folder)
    const linked = await walk()
    assert.deepEqual(
      linked.seen.map((file) => file.path),
      paths.slice(2200, -1)
    )
    console.log('Passed scan of ' + paths.length + ' files in ' + all.requests + ' bounded steps')
  } finally {
    await db.query(
      'DELETE FROM movie_files WHERE movie_id IN (SELECT id FROM movies WHERE root_folder_id=$1)',
      [root.id]
    )
    await db.query('DELETE FROM movies WHERE root_folder_id=$1', [root.id])
    await db.query('DELETE FROM root_folders WHERE id=$1', [root.id])
    await rm(folder, { recursive: true, force: true })
  }
  await checkLostPosition(api, db, env)
}

// A new folder, so without registered files, whose share goes away between two steps and
// leaves another file behind. Swapping folders stands in for the mount.
async function checkLostPosition(api, db, env) {
  const folder = join(env.HAMSTER_MEDIA_ROOT, 'New shelf')
  const away = folder + '.away'
  await mkdir(folder)
  const root = await api('rootfolders', { mediaType: 'movies', path: folder, name: 'New shelf' })
  const step = (after, expected) =>
    api(
      `imports/candidates?rootId=${root.id}&kind=movie` +
        (after ? '&after=' + encodeURIComponent(after) : ''),
      undefined,
      'GET',
      expected
    )
  const names = (report) => report.files.map((file) => file.path)
  // Every remaining file and a normal end.
  async function rest(after) {
    const files = []
    do {
      const report = await step(after)
      assert.deepEqual([report.skipped, report.truncated], [0, report.next != null])
      files.push(...names(report))
      after = report.next
    } while (after)
    return files
  }
  try {
    for (const [below, strays] of [
      ['', ['Aardvark.mkv', 'Zebra.mkv']],
      ['Shelf/', ['Aardvark.mkv', 'Zebra.mkv', 'Shelf/Aardvark.mkv', 'Shelf/Zebra.mkv', 'Shelf']],
    ]) {
      const paths = Array.from({ length: 250 }, (_, i) => `${below}Film ${1000 + i}.mkv`)
      await mkdir(join(folder, below), { recursive: true })
      await Promise.all(paths.map((path) => writeFile(join(folder, path), 'x')))
      const first = await step()
      assert.deepEqual(names(first), paths.slice(0, 100))
      assert.equal(first.next, paths[99])
      assert.deepEqual(await rest(first.next), paths.slice(100))

      for (const stray of strays) {
        await rename(folder, away)
        await mkdir(join(folder, stray, '..'), { recursive: true })
        await writeFile(join(folder, stray), 'leftover')
        // Never the end of the folder, however often it is tried, and the leftover is not offered.
        for (let i = 0; i < 2; i++) await step(first.next, 409)
        await rm(folder, { recursive: true })
        await rename(away, folder)
        // Back again, the same position goes on with exactly the files that were left.
        assert.deepEqual(await rest(first.next), paths.slice(100), stray)
      }

      // The file was renamed on purpose: a new scan is complete.
      await rename(join(folder, first.next), join(folder, `${below}Film 1099b.mkv`))
      await step(first.next, 409)
      paths[99] = `${below}Film 1099b.mkv`
      assert.deepEqual(await rest(), paths)
      await Promise.all(paths.map((path) => rm(join(folder, path))))
      if (below) await rmdir(join(folder, below))
    }
    console.log('Passed scans that lost their position')
  } finally {
    await db.query('DELETE FROM root_folders WHERE id=$1', [root.id])
    await rm(folder, { recursive: true, force: true })
    await rm(away, { recursive: true, force: true })
  }
}
