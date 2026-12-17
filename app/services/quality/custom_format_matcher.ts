import CustomFormat from '#models/custom_format'
import type { CustomFormatSpecification } from '#models/custom_format'
import { parseLanguages } from './language_parser.js'
import { detectJunkSource, parseResolution } from './quality_parser.js'
import db from '@adonisjs/lucid/services/db'

export interface CustomFormatMatch {
  customFormatId: string
  name: string
  score: number
}

export interface CustomFormatScoreResult {
  matches: CustomFormatMatch[]
  totalScore: number
  rejected: boolean
}

/**
 * Matches release titles against custom format specifications
 * and calculates scores based on quality profile assignments.
 */

/**
 * Whole tokens only. Unanchored, "nf" matched "Infinity", "ts" matched
 * "Nights" and "tc" matched "Watcher", so ordinary titles counted as Netflix
 * releases or cam rips. Underscores count as separators.
 */
function hasToken(title: string, pattern: string): boolean {
  return new RegExp(`(?:^|[^a-z0-9])(?:${pattern})(?=$|[^a-z0-9])`, 'i').test(title)
}

const SOURCE_TOKENS: Record<string, string> = {
  bluray: 'blu[ ._-]?ray|bd[ ._-]?remux|bd[ ._-]?rip|br[ ._-]?rip',
  web: 'web|web[ ._-]?dl|web[ ._-]?rip|web[ ._-]?cap|amzn|nf|dsnp|hmax|atvp',
  hdtv: 'hdtv',
  dvd: 'dvd|dvd[ ._-]?rip|dvd[ ._-]?scr|r5',
  remux: 'remux',
}

const CAM_LABELS = new Set(['CAM', 'TELESYNC', 'TELECINE', 'DUBBED CAM'])

const CODEC_TOKENS: Record<string, string> = {
  x264: '[xh][ ._]?264|avc',
  x265: '[xh][ ._]?265|hevc',
  av1: 'av1',
  vp9: 'vp9',
  xvid: 'xvid',
  divx: 'divx',
}

export class CustomFormatMatcher {
  /**
   * Test a single specification against a release title
   */
  testSpecification(spec: CustomFormatSpecification, releaseTitle: string): boolean {
    const title = releaseTitle.toLowerCase()
    const value = spec.value.toLowerCase()
    let result: boolean

    switch (spec.implementation) {
      case 'contains': {
        try {
          const regex = new RegExp(spec.value, 'i')
          result = regex.test(releaseTitle)
        } catch {
          result = title.includes(value)
        }
        break
      }

      case 'notContains': {
        try {
          const regex = new RegExp(spec.value, 'i')
          result = !regex.test(releaseTitle)
        } catch {
          result = !title.includes(value)
        }
        break
      }

      case 'resolution': {
        // The same reading the quality parser gives, so a format and the
        // quality bucket never disagree about what a release is.
        result = parseResolution(releaseTitle) === value
        break
      }

      case 'source': {
        if (value === 'cam') {
          // Reuses the junk detector, which knows to ignore a release group
          // called TS and does not see "ts" in "Nights".
          const junk = detectJunkSource(releaseTitle)
          result = junk !== null && CAM_LABELS.has(junk)
          break
        }
        const pattern = SOURCE_TOKENS[value]
        result = pattern ? hasToken(releaseTitle, pattern) : false
        break
      }

      case 'codec': {
        const pattern = CODEC_TOKENS[value]
        result = pattern ? hasToken(releaseTitle, pattern) : false
        break
      }

      case 'language': {
        // Delegates to the language parser rather than matching the raw string,
        // so a format written for German also catches GERMAN.DL and is not
        // fooled by a film with "German" in its own title.
        const { audio, isMulti } = parseLanguages(releaseTitle)
        result = audio.includes(value) || (value === 'multi' && isMulti)
        break
      }

      case 'releaseGroup': {
        try {
          const regex = new RegExp(`-${spec.value}$`, 'i')
          result = regex.test(releaseTitle)
        } catch {
          result = title.endsWith(`-${value}`)
        }
        break
      }

      default:
        result = false
    }

    return spec.negate ? !result : result
  }

  /**
   * Test if a release title matches a custom format
   * A format matches when:
   * - All 'required' specs pass
   * - At least one non-required spec passes (if any exist)
   */
  matchesFormat(format: CustomFormat, releaseTitle: string): boolean {
    const specs = format.specifications
    if (!specs || specs.length === 0) return false

    const requiredSpecs = specs.filter((s) => s.required)
    const optionalSpecs = specs.filter((s) => !s.required)

    // All required specs must pass
    for (const spec of requiredSpecs) {
      if (!this.testSpecification(spec, releaseTitle)) {
        return false
      }
    }

    // If there are optional specs, at least one must pass
    if (optionalSpecs.length > 0) {
      const anyOptionalMatches = optionalSpecs.some((spec) =>
        this.testSpecification(spec, releaseTitle)
      )
      if (!anyOptionalMatches) {
        return false
      }
    }

    return true
  }

  /**
   * Load the custom formats assigned to a profile, with their per-profile score.
   * Callers that score many releases against one profile should load once and
   * pass the result to scoreReleaseWithFormats instead of hitting the DB per
   * release.
   */
  async loadFormatsForProfile(
    qualityProfileId: string
  ): Promise<{ format: CustomFormat; score: number }[]> {
    const assignments = await db
      .from('quality_profile_custom_formats')
      .join(
        'custom_formats',
        'custom_formats.id',
        'quality_profile_custom_formats.custom_format_id'
      )
      .where('quality_profile_custom_formats.quality_profile_id', qualityProfileId)
      .select(
        'custom_formats.id',
        'custom_formats.name',
        'custom_formats.specifications',
        'quality_profile_custom_formats.score'
      )

    return assignments.map((row) => ({
      format: {
        id: row.id,
        name: row.name,
        specifications:
          typeof row.specifications === 'string'
            ? JSON.parse(row.specifications)
            : row.specifications,
        includeWhenRenaming: false,
      } as CustomFormat,
      score: Number(row.score) || 0,
    }))
  }

  /**
   * Score a release against all custom formats for a quality profile
   */
  async scoreRelease(
    releaseTitle: string,
    qualityProfileId: string
  ): Promise<CustomFormatScoreResult> {
    // Get all custom formats assigned to this quality profile with their scores
    const assignments = await db
      .from('quality_profile_custom_formats')
      .join(
        'custom_formats',
        'custom_formats.id',
        'quality_profile_custom_formats.custom_format_id'
      )
      .where('quality_profile_custom_formats.quality_profile_id', qualityProfileId)
      .select(
        'custom_formats.id',
        'custom_formats.name',
        'custom_formats.specifications',
        'quality_profile_custom_formats.score'
      )

    const matches: CustomFormatMatch[] = []
    let totalScore = 0

    for (const row of assignments) {
      const specs =
        typeof row.specifications === 'string' ? JSON.parse(row.specifications) : row.specifications

      const format = {
        id: row.id,
        name: row.name,
        specifications: specs,
        includeWhenRenaming: false,
      } as CustomFormat

      if (this.matchesFormat(format, releaseTitle)) {
        matches.push({
          customFormatId: row.id,
          name: row.name,
          score: row.score,
        })
        totalScore += row.score
      }
    }

    return {
      matches,
      totalScore,
      rejected: totalScore < -100,
    }
  }

  /**
   * Score a release against explicitly provided custom formats (no DB lookup)
   */
  scoreReleaseWithFormats(
    releaseTitle: string,
    formats: { format: CustomFormat; score: number }[]
  ): CustomFormatScoreResult {
    const matches: CustomFormatMatch[] = []
    let totalScore = 0

    for (const { format, score } of formats) {
      if (this.matchesFormat(format, releaseTitle)) {
        matches.push({
          customFormatId: format.id,
          name: format.name,
          score,
        })
        totalScore += score
      }
    }

    return {
      matches,
      totalScore,
      rejected: totalScore < -100,
    }
  }
}

export const customFormatMatcher = new CustomFormatMatcher()
