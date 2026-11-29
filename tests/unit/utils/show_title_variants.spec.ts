import { test } from '@japa/runner'
import { showTitleVariants } from '#utils/show_title_variants'

test.group('showTitleVariants', () => {
  test('adds the subtitle initials for a franchise title', ({ assert }) => {
    assert.deepEqual(showTitleVariants('Star Trek: The Next Generation'), [
      'startrekthenextgeneration',
      'startrektng',
    ])
  })

  test('leaves a title without a subtitle alone', ({ assert }) => {
    assert.deepEqual(showTitleVariants('Severance'), ['severance'])
  })

  test('skips a one-word subtitle, whose single initial says nothing', ({ assert }) => {
    assert.deepEqual(showTitleVariants('Star Trek: Voyager'), ['startrekvoyager'])
  })
})
