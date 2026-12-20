import { useState } from 'react'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import type { Context } from './Tools'
import { sortOptions } from './sort'

type Profile = { librarySorts: Record<string, string> }
export function useSort(view: string, context?: Pick<Context, 'user' | 'writable' | 'request'>) {
  const cache = useQueryClient()
  const key = ['profile', context?.user.id]
  const profile = useQuery({
    queryKey: key,
    enabled: !!context,
    queryFn: ({ signal }) => context!.request<Profile>('user/profile', undefined, signal),
  })
  const [temporary, setTemporary] = useState<Record<string, string>>({})
  const save = useMutation({
    mutationFn: ({ view, sort }: { view: string; sort: string }) =>
      context!.request('user/library-sort', { view, sort }, undefined, 'PUT'),
    scope: { id: 'library-sort' },
    onSuccess: (_, change) => {
      cache.setQueryData<Profile>(
        key,
        (old) =>
          old && { ...old, librarySorts: { ...old.librarySorts, [change.view]: change.sort } }
      )
    },
  })
  const options = sortOptions(view)
  const selected = temporary[view] ?? profile.data?.librarySorts[view]
  return {
    options,
    sort: options.includes(selected) ? selected : options[0],
    error: save.isError
      ? 'Could not save your sort order.'
      : profile.isError
        ? 'Could not load your sort order.'
        : '',
    change(sort: string) {
      setTemporary((prev) => ({ ...prev, [view]: sort }))
      if (context?.writable) save.mutate({ view, sort })
    },
  }
}
