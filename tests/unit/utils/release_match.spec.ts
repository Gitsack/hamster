import { test } from '@japa/runner'
import {
  isAlbumRelease,
  isTrackRelease,
  matchesSongFile,
  isBookRelease,
  isPackRelease,
  isMovieRelease,
  foldAccents,
} from '#utils/release_match'

test.group('release_match / albums', () => {
  test('accepts ordinary releases of the album', ({ assert }) => {
    const ok = [
      'Radiohead - OK Computer (1997) [FLAC]',
      'Radiohead-OK_Computer-CD-FLAC-1997-GRP',
      'Radiohead - OK Computer (Remastered) 2009 FLAC',
      'Radiohead OK Computer 320kbps',
      'Radiohead - OK Computer',
    ]
    for (const title of ok) {
      assert.isTrue(isAlbumRelease(title, 'Radiohead', 'OK Computer'), title)
    }
  })

  test('rejects discographies and collection packs', ({ assert }) => {
    const packs = [
      'Radiohead - Discography (1993-2016) [FLAC]',
      'Radiohead - Complete Studio Albums incl. OK Computer',
      'Radiohead - 9 Albums [MP3 320]',
      'Radiohead Collection OK Computer Kid A Amnesiac',
      'Radiohead - Box Set - OK Computer',
      'Radiohead 1993-2016 OK Computer',
    ]
    for (const title of packs) {
      assert.isFalse(isAlbumRelease(title, 'Radiohead', 'OK Computer'), title)
    }
  })

  test('rejects other artists and longer titles', ({ assert }) => {
    assert.isFalse(isAlbumRelease('Muse - OK Computer Tribute (2007)', 'Radiohead', 'OK Computer'))
    assert.isFalse(
      isAlbumRelease("Taylor Swift - Red (Taylor's Version) 2021", 'Taylor Swift', 'Red')
    )
    assert.isFalse(isAlbumRelease('The Beatles - Abbey Road Sessions', 'The Beatles', 'Abbey Road'))
  })

  test('handles "The" artists, self-titled albums and edition suffixes', ({ assert }) => {
    assert.isTrue(isAlbumRelease('Beatles - Abbey Road 1969 FLAC', 'The Beatles', 'Abbey Road'))
    assert.isTrue(isAlbumRelease('Weezer - Weezer (1994) [FLAC]', 'Weezer', 'Weezer'))
    assert.isTrue(
      isAlbumRelease(
        'Oasis - Definitely Maybe 1994 FLAC',
        'Oasis',
        'Definitely Maybe (Deluxe Edition)'
      )
    )
    assert.isTrue(isAlbumRelease('Beyonce - Lemonade 2016', 'Beyoncé', 'Lemonade'))
  })

  test('an album that is itself a collection still matches', ({ assert }) => {
    assert.isTrue(
      isAlbumRelease(
        'Sade - The Best of Sade Collection 1994',
        'Sade',
        'The Best of Sade Collection'
      )
    )
    assert.isFalse(
      isPackRelease('Queen - Greatest Hits I II III 1970-2000', 'Greatest Hits 1970-2000', 'music')
    )
  })
})

test.group('release_match / books', () => {
  test('accepts the book in either author order', ({ assert }) => {
    assert.isTrue(
      isBookRelease('J.R.R. Tolkien - The Hobbit (epub)', 'J.R.R. Tolkien', 'The Hobbit')
    )
    assert.isTrue(
      isBookRelease('The Hobbit by Tolkien, J.R.R. [retail]', 'J. R. R. Tolkien', 'The Hobbit')
    )
    assert.isTrue(
      isBookRelease('Frank Herbert - Dune (2005) epub', 'Frank Herbert', 'Dune: Deluxe Edition')
    )
  })

  test('rejects collections and other authors', ({ assert }) => {
    const rejected = [
      'J.K. Rowling - Harry Potter Complete Series (Books 1-7) epub',
      'J.K. Rowling - Harry Potter Box Set',
      "J.K. Rowling - 7 Books Harry Potter and the Philosopher's Stone",
      "Harry Potter and the Philosopher's Stone - Fan Guide by Someone Else",
    ]
    for (const title of rejected) {
      assert.isFalse(
        isBookRelease(title, 'J.K. Rowling', "Harry Potter and the Philosopher's Stone"),
        title
      )
    }
  })
})

test.group('release_match | isMovieRelease', () => {
  test('matches title followed by year', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix 1999 1080p BluRay', ['The Matrix']))
  })

  test('matches title followed by resolution', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix 1080p BluRay', ['The Matrix']))
  })

  test('matches title followed by source', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix BluRay x264', ['The Matrix']))
  })

  test('matches exact title with nothing after', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix', ['The Matrix']))
  })

  test('prevents "The Matrix Reloaded" matching "The Matrix"', ({ assert }) => {
    assert.isFalse(isMovieRelease('The Matrix Reloaded 2003 1080p', ['The Matrix']))
  })

  test('matches with dots in release title', ({ assert }) => {
    assert.isTrue(isMovieRelease('The.Matrix.1999.1080p.BluRay', ['The Matrix']))
  })

  test('handles case-insensitive matching', ({ assert }) => {
    assert.isTrue(isMovieRelease('THE MATRIX 1999 1080p', ['The Matrix']))
  })

  test('matches title followed by WEBRip', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix WEBRip x264', ['The Matrix']))
  })

  test('matches title followed by 720p', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix 720p', ['The Matrix']))
  })

  test('matches title followed by REMUX', ({ assert }) => {
    assert.isTrue(isMovieRelease('The Matrix Remux', ['The Matrix']))
  })

  test('rejects completely different title', ({ assert }) => {
    assert.isFalse(isMovieRelease('Inception 2010 1080p', ['The Matrix']))
  })

  test('matches folded, accented and dropped-letter spellings', ({ assert }) => {
    const titles = ['Léon: The Professional', 'Léon']
    assert.isTrue(isMovieRelease('Leon.The.Professional.1994.1080p.BluRay.x264-GRP', titles))
    assert.isTrue(isMovieRelease('Leon.1994.2160p.UHD.BluRay-GRP', titles))
    assert.isTrue(isMovieRelease('Léon.1994.1080p.BluRay-GRP', titles))
    assert.isTrue(isMovieRelease('Lon.1994.DC.1080p.BluRay.DTS.x264-CtrlHD', titles))
  })

  test('rejects another film from the same year', ({ assert }) => {
    assert.isFalse(
      isMovieRelease('The.Next.Karate.Kid.1994.1080p.BluRay.REMUX.AVC-EPSiLON', [
        'Léon: The Professional',
        'Léon',
      ])
    )
  })

  test('matches an ampersand spelled out or left out', ({ assert }) => {
    assert.isTrue(isMovieRelease('Fast.and.Furious.2009.1080p', ['Fast & Furious']))
    assert.isTrue(isMovieRelease('Fast.Furious.2009.1080p', ['Fast & Furious']))
  })

  test('matches French titles as releases spell them', ({ assert }) => {
    const cases: [string, string][] = [
      ['Le.Fabuleux.Destin.d.Amelie.Poulain.2001.1080p', "Le Fabuleux Destin d'Amélie Poulain"],
      ['Le.Fabuleux.Destin.dAmelie.Poulain.2001.1080p', 'Le Fabuleux Destin d’Amélie Poulain'],
      ['La.Grande.Seduction.2003.1080p', 'La Grande Séduction'],
      ['Ca.Commence.Aujourdhui.1999.1080p', "Ça commence aujourd'hui"],
      ['Sacre.Coeur.2025.1080p', 'Sacré-Cœur'],
      ['A.bout.de.souffle.1960.1080p', 'À bout de souffle'],
      ['Schindlers.List.1993.1080p', "Schindler's List"],
    ]
    for (const [release, title] of cases) assert.isTrue(isMovieRelease(release, [title]), title)
  })

  test('a year in the release must be the movie year, give or take one', ({ assert }) => {
    const is = (release: string, title: string, year: number) =>
      isMovieRelease(release, [title], { year })
    assert.isFalse(is('Leon.2022.1080p.WEB-DL', 'Léon', 1994))
    assert.isTrue(is('Leon.1995.1080p.BluRay', 'Léon', 1994))
    assert.isFalse(is('Blade.Runner.2049.2017.1080p', 'Blade Runner', 1982))
    assert.isFalse(is('Wonder.Woman.1984.2160p.UHD', 'Wonder Woman', 2017))
    assert.isTrue(is('Wonder.Woman.1984.2020.2160p', 'Wonder Woman 1984', 2020))
    assert.isTrue(is('1917.2019.1080p.BluRay', '1917', 2019))
    assert.isTrue(is('Miss Congeniality [2000] 1080p', 'Miss Congeniality', 2000))
  })

  test('a release without a year passes unless one is required', ({ assert }) => {
    const release = 'Leon.1080p.BluRay'
    assert.isTrue(isMovieRelease(release, ['Léon'], { year: 1994 }))
    assert.isFalse(isMovieRelease(release, ['Léon'], { year: 1994, requireYear: true }))
  })

  test('a title in another script matches nothing', ({ assert }) => {
    assert.isFalse(isMovieRelease('1917.2019.1080p.BluRay', ['千と千尋の神隠し']))
  })
})

test.group('release_match | foldAccents', () => {
  test('keeps the base letter', ({ assert }) => {
    assert.equal(foldAccents('Léon Amélie Smørrebrød Straße'), 'Leon Amelie Smorrebrod Strasse')
    assert.equal(foldAccents('àâäçèéêëîïôöùûüÿñœæ'), 'aaaceeeeiioouuuynoeae')
  })
})

test.group('single songs', () => {
  test('requires the full title and artist and rejects packs', ({ assert }) => {
    assert.isTrue(isTrackRelease('坂本 - 光 (Single)', '坂本', '光'))
    assert.isTrue(isTrackRelease('The_Band-Glow-Single-WEB-FLAC', 'The Band', 'Glow'))
    for (const name of [
      'Another Band - Glowworm',
      'Another Band - Glow',
      'The Band - Glow (2025) Full Album',
      'The Band - Glow EP',
      'The Band - Glow Live',
      'Glow - Single',
      'The Band - Glow Discography',
      'The Band - Glory',
    ])
      assert.isFalse(isTrackRelease(name, 'The Band', 'Glow'), name)
  })
  test('a different title tag rules out a file even if its filename matches', ({ assert }) => {
    assert.isFalse(matchesSongFile('Glow', 'Another', '01 - Glow', 'Iris'))
    assert.isTrue(matchesSongFile('Glow', 'Glow', '01', 'Iris'))
    assert.isTrue(matchesSongFile('Glow', undefined, '01 - Iris - Glow', 'Iris'))
    assert.isFalse(matchesSongFile('Glow', undefined, '01 - Glow (Remix)', 'Iris'))
  })
})
