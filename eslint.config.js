import { configApp } from '@adonisjs/eslint-config'
export default [
  {
    ignores: [
      '.claude/**',
      'build/**',
      'tmp/**',
      '.adonisjs/**',
      'database/schema.ts',
      'storybook-static/**',
    ],
  },
  ...configApp(),
]
