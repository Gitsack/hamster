/** Client side of `imports/candidates`: bounded steps that add up to one folder scan. */
export type Candidate = { path: string; matches: { id: string; label: string }[] }
export type Report = {
  files: Candidate[]
  registered: number
  skipped: number
  /** The first few of the skipped entries. */
  unreadable?: string[]
  /** Where the next step continues. Missing once the whole folder was scanned. */
  next?: string | null
  tooDeep?: boolean
  targetsLimited?: boolean
}
export type Scan = {
  selected: string
  kind: string
  report?: Report
  /** Steps in the report. */
  steps?: number
  /** Scan remaining was started and has not reached the end. */
  paused?: boolean
  page?: number
  filter?: string
}
export const pageSize = 100

/** Move a file that was just linked from the unregistered to the registered files. */
export function withoutFile(scan: Scan, path: string): Scan {
  const { report } = scan
  const files = report?.files.filter((file) => file.path !== path)
  if (!report || !files || files.length === report.files.length) return scan
  return { ...scan, report: { ...report, files, registered: report.registered + 1 } }
}

export function addStep(report: Report | undefined, step: Report): Report {
  if (!report) return step
  const known = new Set(report.files.map((file) => file.path))
  return {
    files: [...report.files, ...step.files.filter((file) => !known.has(file.path))],
    registered: report.registered + step.registered,
    skipped: report.skipped + step.skipped,
    unreadable: [...(report.unreadable ?? []), ...(step.unreadable ?? [])].slice(0, 5),
    next: step.next,
    tooDeep: report.tooDeep || step.tooDeep,
    targetsLimited: report.targetsLimited || step.targetsLimited,
  }
}

/**
 * Run steps one after another until the folder ends or `show` returns false. An error
 * ends the run and leaves the last shown report as the place to continue from.
 */
export async function scanSteps(
  report: Report | undefined,
  fetchStep: (after?: string | null) => Promise<Report>,
  show: (report: Report) => boolean
) {
  const visited = new Set([report?.next])
  do {
    const step = await fetchStep(report?.next)
    if (step.next && visited.has(step.next))
      throw new Error('The scan did not get any further. Try again or scan the folder again.')
    visited.add(step.next)
    report = addStep(report, step)
  } while (show(report) && report.next)
}
