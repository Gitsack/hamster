/** The most items one bulk request may change. The server applies the same limit. */
const BATCH = 500

/**
 * Select or clear one item, or with shift every item between it and the last one
 * clicked. A range always ends up like the clicked item, so shift can also clear.
 */
export function toggleRange(
  selected: ReadonlySet<string>,
  order: string[],
  id: string,
  anchor?: string
) {
  const from = anchor === undefined ? -1 : order.indexOf(anchor)
  const to = order.indexOf(id)
  const ids = from < 0 ? [id] : order.slice(Math.min(from, to), Math.max(from, to) + 1)
  const next = new Set(selected)
  const add = !selected.has(id)
  for (const key of ids) {
    if (add) next.add(key)
    else next.delete(key)
  }
  return next
}

export function inBatches(ids: string[]) {
  const batches = []
  for (let i = 0; i < ids.length; i += BATCH) batches.push(ids.slice(i, i + BATCH))
  return batches
}
