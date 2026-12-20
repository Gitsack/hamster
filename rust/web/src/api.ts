export type Api = <T>(
  path: string,
  body?: object,
  signal?: AbortSignal,
  method?: string
) => Promise<T>
