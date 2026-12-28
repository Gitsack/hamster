import { useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { ChevronRight, Circle, CircleCheck } from 'lucide-react'
import type { Api } from './api'
import type { User } from './types'
import { preference } from './preferences'
import { setupSteps, type Overview } from './settingsStatus'
import './setup-checklist.css'

/** Shares the Settings overview query so both screens agree on what is missing. */
export function useSetup(request: Api, user: Pick<User, 'id' | 'isAdmin'>) {
  const overview = useQuery({
    queryKey: ['settings-overview', user.id],
    queryFn: ({ signal }) => request<Overview>('settings/overview', undefined, signal),
    enabled: user.isAdmin,
    staleTime: 0,
  })
  const steps = overview.data ? setupSteps(overview.data) : undefined
  const missing = (key: string) => !!steps?.some((step) => step.key === key && !step.done)
  return { steps, missing, fetching: overview.isFetching }
}

export function SetupChecklist({ request, user }: { request: Api; user: User }) {
  const { steps, fetching } = useSetup(request, user)
  const key = 'setup.checklist.' + user.id
  const [state, setState] = useState(() => preference(key))
  // Decide from fresh data so a cached overview cannot show the card on a configured install.
  if (!steps || (fetching && state !== 'open')) return null
  const required = steps.filter((step) => !step.optional)
  const done = required.filter((step) => step.done).length
  const complete = done === required.length
  // A configured install never sees the card. One that was set up here keeps it until dismissed.
  if (!complete && state !== 'open') setState(preference(key, 'open'))
  if (complete && state !== 'open') return null
  return (
    <section className="setup-checklist" aria-labelledby="setup-title" data-complete={complete}>
      <header>
        <div>
          <h2 id="setup-title">{complete ? 'Setup complete' : 'Finish setup'}</h2>
          <p>
            {complete
              ? 'Hamster can now search, download and file your media.'
              : 'Hamster needs these before it can find and download media.'}
          </p>
        </div>
        {complete ? (
          <button className="primary" onClick={() => setState(preference(key, 'dismissed'))}>
            Dismiss
          </button>
        ) : (
          <span className="setup-progress">
            {done} of {required.length} done
            <progress aria-label="Setup progress" value={done} max={required.length} />
          </span>
        )}
      </header>
      <ol>
        {steps.map((step) => (
          <li key={step.key} data-done={step.done}>
            <a href={step.href}>
              {step.done ? (
                <CircleCheck aria-label="Done" />
              ) : (
                <Circle aria-label={step.optional ? 'Optional' : 'To do'} />
              )}
              <span>
                <strong>{step.label}</strong>
                <small>{step.optional ? 'Optional · ' + step.detail : step.detail}</small>
              </span>
              <ChevronRight />
            </a>
          </li>
        ))}
      </ol>
    </section>
  )
}
