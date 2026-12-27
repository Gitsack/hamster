// Independent check of the stored scrypt format using Node's built-in crypto.
import { randomBytes, scryptSync } from 'node:crypto'

export function passwordHash(password, salt = randomBytes(16)) {
  const key = scryptSync(password, salt, 64, { N: 16384, r: 8, p: 1 })
  const encode = bytes => bytes.toString('base64').replace(/=+$/, '')
  return ['$scrypt', 'n=16384,r=8,p=1', encode(salt), encode(key)].join('$')
}
