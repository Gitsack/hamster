/**
 * File quality service
 *
 * Everything the release title claimed is a guess until the file is on disk.
 * This service does the second pass: probe what actually landed, store it, and
 * compare it to the profile. That is what turns "the download succeeded" into
 * "the download succeeded but the audio is stereo AAC and your profile asks for
 * 5.1" — and gives the UI something concrete to offer a replacement for.
 */

import path from 'node:path'
import logger from '@adonisjs/core/services/logger'
import type { VideoMediaInfo } from '#models/movie_file'
import type QualityProfile from '#models/quality_profile'
import { checkFfmpegAvailable, probeFile, type MediaAnalysis } from '#utils/ffmpeg_utils'
import {
  describeFrame,
  effectiveHeight,
  evaluateFileQuality,
  normalizeProbedAudioCodec,
  normalizeRequirements,
  resolveOriginalLanguage,
  type FileQualityFacts,
  type FileQualityIssue,
} from './quality_requirements.js'
import { qualityNameToId, type MediaType } from './quality_parser.js'
import { languageName, type LanguageCode } from './language_parser.js'
import type { QualityItem } from '#models/quality_profile'

/** Minimum height implied by each video quality bucket id. */
const QUALITY_MIN_HEIGHT: Record<number, number> = {
  1: 2160, // Bluray 2160p
  2: 1080, // Bluray 1080p
  3: 720, // Bluray 720p
  4: 2160, // Web 2160p
  5: 1080, // Web 1080p
  6: 720, // Web 720p
  7: 1080, // HDTV 1080p
  8: 720, // HDTV 720p
  9: 480, // DVD
}

/**
 * Convert an ffprobe result into the media info we persist on file records.
 */
export function analysisToMediaInfo(analysis: MediaAnalysis): VideoMediaInfo {
  const audioLanguages = distinctLanguages(analysis.audioTracks)

  return {
    codec: analysis.videoCodec ?? undefined,
    resolution: analysis.videoHeight ? `${analysis.videoHeight}p` : undefined,
    width: analysis.videoWidth ?? undefined,
    height: analysis.videoHeight ?? undefined,
    bitrate: analysis.videoBitrate ?? undefined,
    videoBitrate: analysis.videoBitrate ?? undefined,
    audioCodec: analysis.audioCodec ?? undefined,
    audioChannels: analysis.audioChannels ?? undefined,
    audioBitrate: analysis.audioBitrate ?? undefined,
    audioProfile: analysis.audioProfile ?? undefined,
    audioChannelLayout: analysis.audioChannelLayout ?? undefined,
    container: analysis.container,
    duration: analysis.duration || undefined,
    audioTracks: analysis.audioTracks,
    audioLanguages: audioLanguages.length > 0 ? audioLanguages : undefined,
  }
}

/**
 * The languages present across a file's audio tracks, in track order and
 * without repeats. Untagged tracks contribute nothing rather than an "unknown"
 * entry — a rule reads the empty list as "we do not know", and one placeholder
 * in it would turn that into a false claim.
 */
export function distinctLanguages(
  tracks: { language: LanguageCode | null }[] | undefined
): LanguageCode[] {
  const seen: LanguageCode[] = []
  for (const track of tracks ?? []) {
    if (track.language && !seen.includes(track.language)) seen.push(track.language)
  }
  return seen
}

/**
 * Probe a video file, returning null when ffprobe is unavailable or the file
 * cannot be read. Callers treat null as "no information", never as "bad file" —
 * a missing ffprobe must not start flagging a whole library.
 */
export async function probeVideoFile(absolutePath: string): Promise<VideoMediaInfo | null> {
  const { ffprobe } = await checkFfmpegAvailable()
  if (!ffprobe) return null

  try {
    const analysis = await probeFile(absolutePath)
    return analysisToMediaInfo(analysis)
  } catch (error) {
    logger.debug({ err: error, path: absolutePath }, 'FileQuality: probe failed')
    return null
  }
}

export function factsFromMediaInfo(info: VideoMediaInfo | null): FileQualityFacts {
  if (!info) {
    return {
      width: null,
      height: null,
      videoCodec: null,
      videoBitrateKbps: null,
      audioCodec: null,
      audioChannels: null,
      audioBitrateKbps: null,
      audioLanguages: [],
    }
  }

  const height = info.height ?? parseHeight(info.resolution)

  return {
    width: info.width ?? null,
    height,
    videoCodec: info.codec ?? null,
    videoBitrateKbps: toKbps(info.videoBitrate ?? info.bitrate),
    audioCodec: normalizeProbedAudioCodec(info.audioCodec, info.audioProfile),
    audioChannels: info.audioChannels ?? null,
    audioBitrateKbps: toKbps(info.audioBitrate),
    audioLanguages: info.audioLanguages ?? distinctLanguages(info.audioTracks),
  }
}

function parseHeight(resolution: string | undefined): number | null {
  if (!resolution) return null
  const match = resolution.match(/(\d{3,4})/)
  return match ? Number.parseInt(match[1], 10) : null
}

function toKbps(bitsPerSecond: number | undefined | null): number | null {
  if (!bitsPerSecond || bitsPerSecond <= 0) return null
  // ffprobe reports bits per second; anything under 10000 is already kbps from
  // an older record we wrote ourselves.
  return bitsPerSecond > 10000 ? Math.round(bitsPerSecond / 1000) : Math.round(bitsPerSecond)
}

/**
 * The height the profile's *lowest allowed* bucket implies. A file below it is
 * worse than anything the profile would have grabbed.
 */
export function minHeightForProfile(items: QualityItem[]): number | null {
  const heights = items
    .filter((item) => item.allowed)
    .map((item) => QUALITY_MIN_HEIGHT[item.id])
    .filter((h): h is number => typeof h === 'number')

  if (heights.length === 0) return null
  return Math.min(...heights)
}

/**
 * Why a downloaded file is below anything its profile accepts, or null when it
 * is not (or there is no profile, or no resolution to judge).
 *
 * The release name is only a claim, and a name with no resolution in it claims
 * nothing at all: "Title.2026.WEB.h264-GRP" can hold a 720x300 encode. This is
 * the check on what actually arrived. The message starts with "Import rejected"
 * so the failed download is blacklisted and the next search picks another one.
 */
export function findProfileResolutionShortfall(
  width: number | null,
  height: number | null,
  profile: Pick<QualityProfile, 'name' | 'items'> | null
): string | null {
  if (!profile) return null
  const minHeight = minHeightForProfile(profile.items ?? [])
  const actual = effectiveHeight(width, height)
  if (minHeight === null || actual === null) return null
  // Same tolerance as the library check: odd encodes like 1916x1036 are fine.
  if (actual + 20 >= minHeight) return null
  return `Import rejected: file is below the quality profile — the video is ${describeFrame(width, height)} but profile "${profile.name}" accepts nothing below ${minHeight}p.`
}

export interface FileQualityAssessment {
  /** Nothing about the file falls short of the profile. */
  meetsProfile: boolean
  issues: FileQualityIssue[]
  /** True when the stored quality bucket is below the profile's cutoff. */
  belowCutoff: boolean
  mediaInfo: VideoMediaInfo | null
}

/**
 * Judge a stored file against its profile. Returns an empty assessment when
 * there is no profile — no profile means no expectations to fall short of.
 */
export function assessFile(
  mediaInfo: VideoMediaInfo | null,
  storedQuality: string | null,
  profile: QualityProfile | null,
  mediaType: MediaType,
  /** The title's own language, for a profile that asks for the original. */
  originalLanguage?: string | null
): FileQualityAssessment {
  if (!profile) {
    return { meetsProfile: true, issues: [], belowCutoff: false, mediaInfo }
  }

  const requirements = resolveOriginalLanguage(
    normalizeRequirements(profile.requirements),
    originalLanguage
  )
  const facts = factsFromMediaInfo(mediaInfo)
  const issues = evaluateFileQuality(facts, requirements, {
    minHeight: minHeightForProfile(profile.items ?? []),
  })

  let belowCutoff = false
  if (storedQuality) {
    const currentId = qualityNameToId(storedQuality, mediaType)
    const allowed = (profile.items ?? []).filter((item) => item.allowed)
    const currentPos = currentId === null ? -1 : allowed.findIndex((i) => i.id === currentId)
    const cutoffPos = allowed.findIndex((i) => i.id === profile.cutoff)
    if (currentPos !== -1 && cutoffPos !== -1) {
      // Items are ordered best-first, so a larger index is a worse quality.
      belowCutoff = currentPos > cutoffPos
    }
  }

  return {
    meetsProfile: issues.length === 0 && !belowCutoff,
    issues,
    belowCutoff,
    mediaInfo,
  }
}

/** The movie card and compact episode rows share one resolution and source. */
export interface MediaInfoParts {
  source: string | null
  video: string | null
  audio: string | null
  languages: string | null
  summary: string | null
}

export function describeMediaInfoParts(
  mediaInfo: VideoMediaInfo | null,
  quality: string | null = null
): MediaInfoParts {
  const info = mediaInfo ?? {}
  // Stored quality can be "2160p BluRay", "WEB-DL-1080p", or just "720p".
  // Keep the source, but only use the filename's resolution as a last resort.
  const label = quality?.trim().replace(/_/g, ' ') ?? ''
  const resolutionToken = /\b(?:\d{3,4}[pi]|4k|uhd|fullhd|sd)\b/gi
  const claimed = label.match(resolutionToken)?.[0]
  const source = label.replace(resolutionToken, '').replace(/^[\s.-]+|[\s.-]+$/g, '')
  const resolution = info.height
    ? info.width
      ? `${info.width} × ${info.height}`
      : `${info.height}p`
    : info.resolution || (claimed ? `${claimed} (filename)` : null)

  const audioCodec =
    normalizeProbedAudioCodec(info.audioCodec, info.audioProfile) ?? info.audioCodec
  const channels = info.audioChannels
  const channelLabel =
    channels === 6 ? '5.1' : channels === 8 ? '7.1' : channels === 2 ? '2.0' : null
  const audio = join([audioCodec, channelLabel], ' ')
  const languages = info.audioLanguages ?? distinctLanguages(info.audioTracks)
  const languageTag = languages.map((code) => code.toUpperCase()).join('/')
  const sourceLabel = source && source.toLowerCase() !== 'unknown' ? source : null

  return {
    source: sourceLabel,
    video: join([resolution, info.codec], ' '),
    audio,
    languages: languages.length > 0 ? languages.map(languageName).join(', ') : null,
    summary: join([resolution, sourceLabel, info.codec, audio, languageTag], ' · '),
  }
}

export function describeMediaInfo(
  info: VideoMediaInfo | null,
  quality: string | null = null
): string | null {
  return describeMediaInfoParts(info, quality).summary
}

function join(parts: (string | null | undefined)[], separator: string): string | null {
  const kept = parts.filter(Boolean)
  return kept.length > 0 ? kept.join(separator) : null
}

/**
 * Backfill media info for a file imported before we started probing, or scanned
 * in from an existing library. Probes once and persists, so the cost is paid on
 * first view and never again.
 *
 * Returns the existing info untouched when there is nothing to do. Failure is
 * silent by design: a library on a disconnected mount should render, not error.
 */
export async function ensureMediaInfo<
  T extends { mediaInfo: VideoMediaInfo | null; relativePath: string; save(): Promise<unknown> },
>(file: T, rootFolderPath: string | null | undefined): Promise<VideoMediaInfo | null> {
  // `audioTracks` is the newer half of this record. A file probed before we
  // read stream tags has an audioCodec and no tracks, and skipping on the codec
  // alone would leave every existing library permanently language-blind.
  if (file.mediaInfo?.audioCodec && file.mediaInfo.audioTracks) return file.mediaInfo
  if (!rootFolderPath) return file.mediaInfo

  const info = await probeVideoFile(path.join(rootFolderPath, file.relativePath))
  if (!info) return file.mediaInfo

  file.mediaInfo = info
  await file.save().catch((err: unknown) => {
    logger.debug({ err }, 'FileQuality: failed to persist backfilled media info')
  })
  return info
}
