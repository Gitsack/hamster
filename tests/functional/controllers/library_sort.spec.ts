import { test } from '@japa/runner'
import env from '#start/env'
import { localAccessService } from '#services/auth/local_access_service'
import { UserFactory } from '../../../database/factories/user_factory.js'

const baseUrl = `http://${env.get('HOST')}:${env.get('PORT')}`

test('Library sorts belong to the signed-in user and survive a new visit', async ({
  assert,
  cleanup,
}) => {
  const previous = await localAccessService.getOptions()
  const member = await UserFactory.create({ email: 'library-sort@example.com' })
  cleanup(async () => {
    await localAccessService.setOptions(previous)
    await member.delete()
  })
  member.preferences = { other: true }
  await member.save()
  await localAccessService.setOptions({ enabled: true, userId: member.id })

  const save = (view: string, sort: string) =>
    fetch(`${baseUrl}/api/v1/user/library-sort`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json', 'Accept': 'application/json' },
      body: JSON.stringify({ view, sort }),
    })
  const results = await Promise.all([save('movies', 'Newest Year'), save('music-files', 'Album')])
  assert.deepEqual(
    results.map((result) => result.status),
    [204, 204]
  )
  const updated = await save('movies', 'Recently Added')
  assert.equal(updated.status, 204)
  const invalid = await save('unknown', 'Album')
  assert.equal(invalid.status, 422)
  const expected = { 'movies': 'Recently Added', 'music-files': 'Album' }
  await member.refresh()
  assert.deepEqual(member.preferences, { other: true, librarySorts: expected })

  const library = (version = '') =>
    fetch(`${baseUrl}/library`, {
      headers: {
        'X-Inertia': 'true',
        'X-Inertia-Version': version,
        'X-Requested-With': 'XMLHttpRequest',
      },
    })
  const probe = await library()
  const { version } = (await probe.json()) as { version?: string }
  const visit = async () => {
    const response = await library(version)
    assert.equal(response.status, 200)
    const page = (await response.json()) as { props: { librarySorts: Record<string, string> } }
    return page.props.librarySorts
  }
  assert.deepEqual(await visit(), expected)
  const other = await UserFactory.create({ email: 'other-library-sort@example.com' })
  cleanup(() => other.delete())
  await localAccessService.setOptions({ enabled: true, userId: other.id })
  assert.deepEqual(await visit(), {})
})
