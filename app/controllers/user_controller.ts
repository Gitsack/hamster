import type { HttpContext } from '@adonisjs/core/http'
import hash from '@adonisjs/core/services/hash'
import db from '@adonisjs/lucid/services/db'
import vine from '@vinejs/vine'

const librarySortValidator = vine.compile(
  vine.object({
    view: vine.enum([
      'movies',
      'tv',
      'music',
      'music-files',
      'books',
      'books-files',
      'missing',
    ] as const),
    sort: vine.string().trim().minLength(1).maxLength(64),
  })
)

export default class UserController {
  async updateLibrarySort({ auth, request, response }: HttpContext) {
    const { view, sort } = await request.validateUsing(librarySortValidator)
    // Merge in the database so concurrent changes to other views are preserved.
    await db
      .from('users')
      .where('id', auth.user!.id)
      .update({
        preferences: db.raw(
          `jsonb_set(coalesce(preferences, '{}'), '{librarySorts}',
          coalesce(preferences->'librarySorts', '{}') || ?::jsonb)`,
          [JSON.stringify({ [view]: sort })]
        ),
        updated_at: db.raw('now()'),
      })
    return response.noContent()
  }

  async updateProfile({ auth, request, response }: HttpContext) {
    const user = auth.user!
    const { fullName } = request.only(['fullName'])

    user.fullName = fullName || null
    await user.save()

    return response.json({ success: true })
  }

  async changePassword({ auth, request, response }: HttpContext) {
    const user = auth.user!
    const { currentPassword, newPassword } = request.only(['currentPassword', 'newPassword'])

    if (!currentPassword || !newPassword) {
      return response.badRequest({ error: 'Both current and new passwords are required' })
    }

    if (newPassword.length < 8) {
      return response.badRequest({ error: 'New password must be at least 8 characters' })
    }

    const isValid = await hash.verify(user.password, currentPassword)
    if (!isValid) {
      return response.badRequest({ error: 'Current password is incorrect' })
    }

    user.password = newPassword
    await user.save()

    return response.json({ success: true })
  }
}
