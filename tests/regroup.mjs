// Called only by fresh.mjs on its newly created database and temporary media roots.
import assert from 'node:assert/strict'
import { access, copyFile, mkdir } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

// Tagged "Die schöne Müllerin" by Franz Schubert, disc 2, track 3.
const tagged = (type) =>
  fileURLToPath(new URL('../crates/imports/src/regroup/fixtures/tagged.' + type, import.meta.url))

export async function checkRegroup(api, base, db, env, viewer) {
  const insert = async (sql, values) => (await db.query(sql + ' RETURNING id', values)).rows[0].id
  const folder = async (name) => {
    const path = join(env.HAMSTER_MEDIA_ROOT, name)
    await mkdir(path)
    const id = await insert(
      "INSERT INTO root_folders(name,path,media_type,created_at) VALUES($1,$2,'music',now())",
      [name, path]
    )
    return { id, path }
  }
  const album = async (root, artist, title) => {
    const artistId = await insert(
      'INSERT INTO artists(name,root_folder_id,created_at) VALUES($1,$2,now())',
      [artist, root.id]
    )
    const id = await insert('INSERT INTO albums(artist_id,title,created_at) VALUES($1,$2,now())', [
      artistId,
      title,
    ])
    await db.query(
      `INSERT INTO tracks(album_id,title,disc_number,track_number,created_at)
       SELECT $1,'Lied '||d||'-'||n,d,n,now() FROM generate_series(1,2) d, generate_series(1,3) n`,
      [id]
    )
    return id
  }
  const file = async (root, albumId, path, type, number) => {
    await mkdir(dirname(join(root.path, path)), { recursive: true })
    await copyFile(tagged(type), join(root.path, path))
    return insert(
      `INSERT INTO track_files(album_id,track_id,relative_path,size_bytes,created_at)
       SELECT $1,id,$2,1,now() FROM tracks WHERE album_id=$1 AND disc_number=1 AND track_number=$3`,
      [albumId, path, number]
    )
  }
  const one = await folder('music1')
  const two = await folder('music2')
  const mixed = await album(one, 'Old', 'Sammlung')
  const near = await album(one, 'Franz Schubert', 'Die schöne Müllerin')
  const stray = await album(two, 'Old', 'Sammlung')
  const relinked = await file(one, mixed, 'Alt/x/a.flac', 'flac', 1)
  const duplicate = await file(one, mixed, 'Alt/y/b.mp3', 'mp3', 2)
  const named = await file(one, mixed, 'Old - Sammlung/c.m4a', 'm4a', 3)
  const far = await file(two, stray, 'Alt/x/d.ogg', 'ogg', 1)
  await file(two, stray, 'Alt/y/e.ogg', 'ogg', 2)
  const links = async () =>
    (await db.query('SELECT id,album_id,track_id FROM track_files ORDER BY id')).rows
  const repair = (id) => 'albums/' + id + '/regroup'

  // Guests and household members can neither look nor write.
  const before = await links()
  await api('files/music/regroup', undefined, 'GET', 401, null)
  await api('files/music/regroup', undefined, 'GET', 403, viewer.token)
  for (const session of [null, viewer.token]) {
    await api(repair(mixed), {}, 'POST', 403, session)
    await api(repair(mixed), { apply: true }, 'POST', 403, session)
  }
  assert.deepEqual(await links(), before)

  const suspects = await api('files/music/regroup')
  assert.deepEqual(
    suspects.filter((row) => [mixed, stray, near].includes(row.id)).map((row) => row.id),
    [mixed, stray]
  )
  assert.deepEqual(suspects.find((row) => row.id === mixed), {
    id: mixed,
    title: 'Sammlung',
    artist: 'Old',
    files: 3,
    folders: 3,
  })

  await api(repair('00000000-0000-4000-8000-000000000001'), {}, 'POST', 404)
  await api(repair(mixed), { appply: true }, 'POST', 422)
  const preview = await api(repair(mixed), {})
  assert.deepEqual(await links(), before)
  assert.deepEqual(
    [preview.applied, preview.kept, preview.moved, preview.unlinked, preview.rootPath],
    [false, 1, 1, 1, one.path]
  )
  const row = (report, id) => report.files.find((entry) => entry.id === id)
  const move = row(preview, relinked)
  assert.equal(move.action, 'move')
  assert.equal(move.target.albumId, near)
  assert.equal(move.target.rootPath, one.path)
  assert.equal(move.target.track, 'Lied 2-3')
  assert.deepEqual(move.tags, {
    artist: 'Franz Schubert',
    album: 'Die schöne Müllerin',
    title: 'Das Wandern',
  })
  assert.equal(row(preview, duplicate).action, 'unlink')
  assert.match(row(preview, duplicate).reason, /no free track/)
  assert.equal(row(preview, named).action, 'keep')
  assert.match(row(preview, named).reason, /path names this album/)

  const applied = await api(repair(mixed), { apply: true })
  assert.equal(applied.applied, true)
  assert.deepEqual(applied.files, preview.files)
  const after = await links()
  assert.equal(after.find((entry) => entry.id === relinked).album_id, near)
  assert.ok(!after.some((entry) => entry.id === duplicate))
  await access(join(one.path, 'Alt/y/b.mp3'))
  // The moved file still plays from its unchanged path.
  const stream = await fetch(base + '/api/v1/playback/stream/' + relinked, {
    method: 'HEAD',
    headers: { Authorization: 'Bearer ' + viewer.token },
  })
  assert.equal(stream.status, 200)

  // The album the tags name lives in another library folder: nothing changes.
  const kept = await api(repair(stray), { apply: true })
  assert.deepEqual([kept.kept, kept.moved, kept.unlinked], [2, 0, 0])
  assert.ok(row(kept, far).reason.includes(one.path))
  assert.deepEqual(await links(), after)
  console.log('Passed album regroup permissions, preview, relinking and separate library folders')
}
