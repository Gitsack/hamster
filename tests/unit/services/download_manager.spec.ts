import { test } from '@japa/runner'
import {
  DownloadManager,
  IMPORT_HUNG_MS,
  isImportHung,
  isUniqueViolation,
  missingPathVerdict,
  PATH_MISS_GRACE_MS,
} from '#services/download_clients/download_manager'
import { sabnzbdService } from '#services/download_clients/sabnzbd_service'
import Download from '#models/download'
import DownloadClient from '#models/download_client'
import { DownloadFactory } from '../../../database/factories/download_factory.js'

// Replicate private mapSabnzbdStatus from DownloadManager
function mapSabnzbdStatus(
  status: string
): 'queued' | 'downloading' | 'paused' | 'completed' | 'failed' | 'importing' {
  switch (status) {
    case 'Downloading':
    case 'Grabbing':
    case 'Fetching':
      return 'downloading'
    case 'Paused':
      return 'paused'
    case 'Queued':
      return 'queued'
    case 'Verifying':
    case 'Repairing':
    case 'Extracting':
    case 'Moving':
    case 'Running':
      return 'importing'
    default:
      return 'queued'
  }
}

// Replicate private parseTimeLeft from DownloadManager
function parseTimeLeft(timeleft: string): number {
  if (!timeleft || timeleft === 'Unknown') return 0

  const parts = timeleft.split(':')
  if (parts.length === 3) {
    return (
      Number.parseInt(parts[0]) * 3600 + Number.parseInt(parts[1]) * 60 + Number.parseInt(parts[2])
    )
  }
  return 0
}

test.group('DownloadManager | mapSabnzbdStatus', () => {
  test('maps Downloading to downloading', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Downloading'), 'downloading')
  })

  test('maps Grabbing to downloading', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Grabbing'), 'downloading')
  })

  test('maps Fetching to downloading', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Fetching'), 'downloading')
  })

  test('maps Paused to paused', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Paused'), 'paused')
  })

  test('maps Queued to queued', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Queued'), 'queued')
  })

  test('maps Verifying to importing', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Verifying'), 'importing')
  })

  test('maps Repairing to importing', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Repairing'), 'importing')
  })

  test('maps Extracting to importing', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Extracting'), 'importing')
  })

  test('maps Moving to importing', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Moving'), 'importing')
  })

  test('maps Running to importing', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('Running'), 'importing')
  })

  test('maps unknown status to queued', ({ assert }) => {
    assert.equal(mapSabnzbdStatus('SomeUnknownStatus'), 'queued')
  })

  test('maps empty string to queued', ({ assert }) => {
    assert.equal(mapSabnzbdStatus(''), 'queued')
  })
})

test.group('DownloadManager | parseTimeLeft', () => {
  test('parses HH:MM:SS format', ({ assert }) => {
    assert.equal(parseTimeLeft('01:30:45'), 1 * 3600 + 30 * 60 + 45)
  })

  test('parses zero time', ({ assert }) => {
    assert.equal(parseTimeLeft('00:00:00'), 0)
  })

  test('parses hours only', ({ assert }) => {
    assert.equal(parseTimeLeft('02:00:00'), 7200)
  })

  test('parses minutes only', ({ assert }) => {
    assert.equal(parseTimeLeft('00:15:00'), 900)
  })

  test('parses seconds only', ({ assert }) => {
    assert.equal(parseTimeLeft('00:00:30'), 30)
  })

  test('returns 0 for empty string', ({ assert }) => {
    assert.equal(parseTimeLeft(''), 0)
  })

  test('returns 0 for Unknown', ({ assert }) => {
    assert.equal(parseTimeLeft('Unknown'), 0)
  })

  test('returns 0 for invalid format', ({ assert }) => {
    assert.equal(parseTimeLeft('5 minutes'), 0)
  })

  test('returns 0 for two-part format', ({ assert }) => {
    assert.equal(parseTimeLeft('15:30'), 0)
  })

  test('handles large hour values', ({ assert }) => {
    assert.equal(parseTimeLeft('100:00:00'), 360000)
  })
})

test.group('DownloadManager | missingPathVerdict', () => {
  test('waits on the first miss and remembers when it started', ({ assert }) => {
    const verdict = missingPathVerdict(undefined, 1_000)
    assert.deepEqual(verdict, { firstMissAt: 1_000, fail: false })
  })

  test('keeps waiting inside the grace window', ({ assert }) => {
    const verdict = missingPathVerdict(1_000, 1_000 + PATH_MISS_GRACE_MS - 1)
    assert.isFalse(verdict.fail)
    assert.equal(verdict.firstMissAt, 1_000)
  })

  test('fails once the grace window has passed', ({ assert }) => {
    assert.isTrue(missingPathVerdict(1_000, 1_000 + PATH_MISS_GRACE_MS).fail)
  })
})

test.group('DownloadManager | isImportHung', () => {
  test('a slow import is not hung', ({ assert }) => {
    // A 10 GB remux onto a network share takes many minutes; that is not a hang
    assert.isFalse(isImportHung(0, 30 * 60 * 1000))
  })

  test('an import past the backstop is hung', ({ assert }) => {
    assert.isTrue(isImportHung(0, IMPORT_HUNG_MS))
  })

  test('nothing in flight is never hung', ({ assert }) => {
    assert.isFalse(isImportHung(undefined, IMPORT_HUNG_MS * 2))
  })
})

test.group('DownloadManager | claimImport', () => {
  test('a second claim on a download fails until the first is released', ({ assert }) => {
    const manager = new DownloadManager()
    assert.isTrue(manager.claimImport('dl-1'))
    assert.isFalse(manager.claimImport('dl-1'))
    assert.isTrue(manager.claimImport('dl-2'))
    manager.releaseImport('dl-1')
    assert.isTrue(manager.claimImport('dl-1'))
  })

  test('retryImport leaves a claimed download alone', async ({ assert }) => {
    const manager = new DownloadManager()
    assert.isTrue(manager.claimImport('dl-1'))
    // In flight: returns before touching the download, so a bare stub is enough.
    await manager.retryImport({ id: 'dl-1', title: 'x' } as any)
    assert.isFalse(manager.claimImport('dl-1'))
  })
})

test.group('DownloadManager | refreshQueue', () => {
  test('callers arriving during a refresh share it instead of starting another', async ({
    assert,
  }) => {
    const manager = new DownloadManager()
    let runs = 0
    let finish!: () => void
    ;(manager as any).refreshAllClients = () => {
      runs++
      return new Promise<void>((resolve) => (finish = resolve))
    }

    const first = manager.refreshQueue()
    const second = manager.refreshQueue()
    finish()
    await Promise.all([first, second])
    assert.equal(runs, 1)

    // Once it is done, the next call starts a fresh one.
    const third = manager.refreshQueue()
    finish()
    await third
    assert.equal(runs, 2)
  })
})

test.group('DownloadManager | isUniqueViolation', () => {
  test('recognises the postgres unique_violation code only', ({ assert }) => {
    assert.isTrue(isUniqueViolation({ code: '23505' }))
    assert.isFalse(isUniqueViolation({ code: '23503' }))
    assert.isFalse(isUniqueViolation(new Error('boom')))
    assert.isFalse(isUniqueViolation(null))
  })
})

test.group('DownloadManager | grab confirmed during a queue refresh', (group) => {
  let client: DownloadClient
  const originalGetQueue = sabnzbdService.getQueue
  const originalGetHistory = sabnzbdService.getHistory

  group.setup(async () => {
    client = await DownloadClient.create({
      name: 'RefreshRaceTest SABnzbd',
      type: 'sabnzbd',
      enabled: false,
      priority: 99,
      removeCompletedDownloads: false,
      removeFailedDownloads: false,
      settings: { host: 'localhost', port: 8080, apiKey: 'test' },
    })
  })

  group.teardown(async () => {
    sabnzbdService.getQueue = originalGetQueue
    sabnzbdService.getHistory = originalGetHistory
    await Download.query().where('downloadClientId', client.id).delete()
    await client.delete()
  })

  test('the job keeps the grab row and gets no second, untracked one', async ({ assert }) => {
    const nzoId = 'SABnzbd_nzo_race_test'
    const jobName = 'Refresh Race Test 2013 2160p BDRip x265-GRP'

    // The grab has created its row but not yet heard back from the client.
    const grab = await DownloadFactory.create({
      title: 'Refresh.Race.Test.2013.2160p.BDRip.x265-GRP',
      downloadClientId: client.id,
      status: 'queued',
      nzbInfo: { guid: 'race-guid', title: 'Refresh.Race.Test.2013.2160p.BDRip.x265-GRP' },
    })

    // The refresh has already read its snapshot of rows. While it waits on the
    // client, the grab is confirmed: the row now has the job's id.
    sabnzbdService.getQueue = async () => {
      grab.externalId = nzoId
      grab.status = 'downloading'
      await grab.save()
      return {
        status: 'Downloading',
        speed: '0',
        kbpersec: '0',
        mbleft: '1000',
        mb: '1000',
        noofslots: 1,
        slots: [
          {
            nzo_id: nzoId,
            filename: jobName,
            status: 'Downloading',
            percentage: '12',
            mb: '1000',
            mbleft: '880',
            timeleft: '0:10:00',
          },
        ],
      } as any
    }
    sabnzbdService.getHistory = async () => ({ noofslots: 0, slots: [] }) as any

    await (new DownloadManager() as any).refreshClientQueue(client)

    const rows = await Download.query().where('externalId', nzoId)
    assert.lengthOf(rows, 1)
    assert.equal(rows[0].id, grab.id)
    assert.equal(rows[0].progress, 12)
  })
})
