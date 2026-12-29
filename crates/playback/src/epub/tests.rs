use super::*;
use crate::tests::user;
use axum::body::to_bytes;
use sqlx::postgres::PgPoolOptions;
use std::{fs, path::Path as Dir, process::Command};

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/epub/book");

/// Packs the fixture, with files changed (`Some`) or left out (`None`).
fn pack(target: &Dir, changes: &[(&str, Option<&[u8]>)], options: &[&str]) {
    let copy = tempfile::tempdir().unwrap();
    let copied = Command::new("cp")
        .args(["-r", FIXTURE])
        .arg(copy.path())
        .status();
    assert!(copied.unwrap().success());
    let root = copy.path().join("book");
    for (path, content) in changes {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        match content {
            Some(content) => fs::write(path, content).unwrap(),
            None => fs::remove_file(path).unwrap(),
        }
    }
    let packed = Command::new("bsdtar")
        .args(["--format", "zip"])
        .args(options)
        .arg("-cf")
        .arg(target)
        .arg("-C")
        .arg(&root)
        .args(["mimetype", "META-INF", "OEBPS"])
        .status();
    assert!(packed.unwrap().success());
}

async fn loaded(changes: &[(&str, Option<&[u8]>)]) -> Result<Book, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("book.epub");
    pack(&path, changes, &[]);
    load(&File::open(&path).await.unwrap())
        .await
        .map_err(|status| problem(status).1.0["error"].as_str().unwrap().to_owned())
}

fn outline(book: &Book) -> Vec<(&str, usize, Option<&str>, usize)> {
    book.contents
        .iter()
        .map(|h| (h.title.as_str(), h.chapter, h.anchor.as_deref(), h.depth))
        .collect()
}

#[tokio::test]
async fn reads_the_structure_of_epub_2_and_3() {
    let book = loaded(&[]).await.unwrap();
    let paths: Vec<_> = book.chapters.iter().map(|c| c.path.as_str()).collect();
    // Missing chapters and ones outside the archive are left out.
    assert_eq!(
        paths,
        [
            "OEBPS/text/cover.xhtml",
            "OEBPS/text/one harbour.xhtml",
            "OEBPS/text/hostile.xhtml",
            "OEBPS/text/notes.xhtml"
        ]
    );
    assert_eq!(book.language.as_deref(), Some("en"));
    assert!(!book.rtl);
    let real = fs::metadata(format!("{FIXTURE}/OEBPS/text/one harbour.xhtml")).unwrap();
    assert_eq!(book.chapters[1].size, real.len());
    assert_eq!(
        outline(&book),
        [
            ("Cover", 0, None, 0),
            ("The Quiet Harbour", 1, None, 0),
            ("Evening", 1, Some("evening"), 1),
            ("Storm", 2, None, 1),
            ("Notes", 3, None, 0),
        ]
    );
    // Without the navigation of EPUB 3, or with a broken one, the EPUB 2 table is used.
    for nav in [None, Some(&b"<html><nav>"[..])] {
        let book = loaded(&[("OEBPS/nav.xhtml", nav)]).await.unwrap();
        assert_eq!(
            outline(&book),
            [
                ("The Quiet Harbour", 1, None, 0),
                ("Evening", 1, Some("evening"), 1),
                ("Notes", 3, None, 0),
            ]
        );
    }
}

#[tokio::test]
async fn right_to_left_follows_the_language_and_the_spine() {
    let package = fs::read_to_string(format!("{FIXTURE}/OEBPS/package.opf")).unwrap();
    for (language, spine, rtl) in [
        ("ar", "", true),
        ("he-IL", "", true),
        ("en", "", false),
        ("x-own", " page-progression-direction=\"rtl\"", true),
        // The lines of these are set horizontally.
        ("ja", " page-progression-direction=\"rtl\"", false),
    ] {
        let text = package
            .replace("<dc:language>en<", &format!("<dc:language>{language}<"))
            .replace("<spine", &format!("<spine{spine}"));
        let book = loaded(&[("OEBPS/package.opf", Some(text.as_bytes()))])
            .await
            .unwrap();
        assert_eq!(book.rtl, rtl, "{language}");
    }
}

#[tokio::test]
async fn explains_protected_and_broken_books() {
    let encryption = |algorithm: &str| {
        format!(
            "<encryption xmlns='urn:oasis:names:tc:opendocument:xmlns:container' \
             xmlns:enc='http://www.w3.org/2001/04/xmlenc#'><enc:EncryptedData>\
             <enc:EncryptionMethod Algorithm='{algorithm}'/></enc:EncryptedData></encryption>"
        )
    };
    let aes = encryption("http://www.w3.org/2001/04/xmlenc#aes128-cbc");
    let fonts = encryption("http://www.idpf.org/2008/embedding");
    let file = "META-INF/encryption.xml";
    let drm = loaded(&[(file, Some(aes.as_bytes()))]).await.err().unwrap();
    assert!(drm.contains("DRM"), "{drm}");
    let apple = loaded(&[("META-INF/sinf.xml", Some(b"<sinf/>"))]).await;
    assert!(apple.err().unwrap().contains("DRM"));
    // Scrambled fonts are common in books anyone may read.
    assert!(loaded(&[(file, Some(fonts.as_bytes()))]).await.is_ok());
    for (path, content) in [
        ("META-INF/container.xml", None),
        ("OEBPS/package.opf", None),
        (
            "OEBPS/package.opf",
            Some(&b"<package><manifest/><spine/></package>"[..]),
        ),
        ("OEBPS/package.opf", Some(&b"<package>"[..])),
    ] {
        let error = loaded(&[(path, content)]).await.err().unwrap();
        assert!(error.contains("damaged"), "{path} {error}");
    }
}

#[tokio::test]
async fn entities_and_deep_nesting_stay_harmless() {
    // The declarations are ignored, so nothing grows and nothing is read from disk.
    let package = fs::read_to_string(format!("{FIXTURE}/OEBPS/package.opf")).unwrap();
    let bomb = package
        .replace(
            "<package",
            "<!DOCTYPE package [<!ENTITY a \"aaaaaaaaaa\"><!ENTITY b \"&a;&a;&a;&a;&a;\">\
             <!ENTITY x SYSTEM \"file:///etc/passwd\">]><package",
        )
        .replace("<dc:language>en<", "<dc:language>&b;&x;<");
    let book = loaded(&[("OEBPS/package.opf", Some(bomb.as_bytes()))]).await;
    assert_eq!(book.unwrap().language, None);
    let deep = format!(
        "<html><nav>{}{}</nav></html>",
        "<ol><li>".repeat(50_000),
        "</li></ol>".repeat(50_000)
    );
    let book = loaded(&[("OEBPS/nav.xhtml", Some(deep.as_bytes()))]).await;
    assert_eq!(book.unwrap().contents.len(), 3);
}

#[test]
fn links_never_leave_the_archive() {
    let from = "OEBPS/text/one.xhtml";
    let to = |href: &str| resolve(from, href).map(|(path, _)| path);
    assert_eq!(to("two.xhtml").as_deref(), Some("OEBPS/text/two.xhtml"));
    assert_eq!(to("../a%20b.png").as_deref(), Some("OEBPS/a b.png"));
    assert_eq!(to("/cover.jpg?x=1").as_deref(), Some("cover.jpg"));
    assert_eq!(
        resolve(from, "#n%201"),
        Some((from.into(), Some("n 1".into())))
    );
    for href in [
        "../../../etc/passwd",
        "..%2f..%2f..%2fetc/passwd",
        "https://example.com/a",
        "//example.com/a",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "data:text/html,x",
    ] {
        assert_eq!(to(href), None, "{href}");
    }
}

#[test]
fn listings_give_names_and_sizes() {
    let found = members(
        "drwxr-xr-x  0 0      0           0 Jan  1  2020 dir/\n\
         -rw-r--r--  0 0      0        5000 Dec 29 07:37 K\u{e4}se [1].xhtml\n\
         -rw-r--r--  0 0      0           2 Dec 29 07:37  lead  two.txt\n\
         -rw-r--r--  0 0      0           7 Dec 29 07:37 same\n\
         -rw-r--r--  0 0      0           9 Dec 29 07:37 same\n\
         lrwxr-xr-x  0 0      0           0 Dec 29 07:37 link -> /etc/passwd\n\
         -rw-r--r--  0 0      0           3 Dec 29 07:37 a\\303\\251\n\
         -rw broken",
    );
    let mut names: Vec<_> = found
        .iter()
        .map(|(n, (_, size))| (n.as_str(), *size))
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            (" lead  two.txt", 2),
            ("K\u{e4}se [1].xhtml", 5000),
            ("a\u{e9}", 3),
            ("same", 7)
        ]
    );
}

#[test]
fn text_is_decoded_like_the_book_declares() {
    assert_eq!(decode("\u{feff}Käse".as_bytes()), "Käse");
    assert_eq!(decode(b"\xff\xfeH\0i\0"), "Hi");
    assert_eq!(decode(b"\xfe\xff\0H\0i"), "Hi");
    assert_eq!(decode(b"K\xe4se"), "Käse");
    assert_eq!(
        well_formed("a&nbsp;b & c &#228; &amp;"),
        "a b &amp; c &#228; &amp;"
    );
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn serves_only_members_and_nothing_active() -> Result<(), sqlx::Error> {
    let dir = tempfile::tempdir().unwrap();
    let db = PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("TEST_DATABASE_URL").unwrap())
        .await?;
    sqlx::raw_sql(
        "SET search_path TO pg_temp, pg_catalog;
        CREATE TEMP TABLE root_folders AS SELECT * FROM public.root_folders WITH NO DATA;
        CREATE TEMP TABLE authors AS SELECT * FROM public.authors WITH NO DATA;
        CREATE TEMP TABLE books AS SELECT * FROM public.books WITH NO DATA;
        CREATE TEMP TABLE book_files AS SELECT * FROM public.book_files WITH NO DATA;",
    )
    .execute(&db)
    .await?;
    let id = Uuid::new_v4();
    let root = dir.path().join("library");
    fs::create_dir(&root).unwrap();
    for (statement, value) in [
        (
            "INSERT INTO root_folders(id,path) VALUES ($1,$2)",
            root.to_str().unwrap(),
        ),
        (
            "INSERT INTO authors(id,root_folder_id,name) VALUES ($1,$1,$2)",
            "A",
        ),
        (
            "INSERT INTO books(id,author_id,title) VALUES ($1,$1,$2)",
            "B",
        ),
    ] {
        sqlx::query(statement)
            .bind(id)
            .bind(value)
            .execute(&db)
            .await?;
    }
    let png = [&b"\x89PNG"[..], &[7; 20]].concat();
    let zeros = vec![0; LIMIT as usize + 1];
    let long = vec![b'a'; TEXT + 1];
    let changes: &[(&str, Option<&[u8]>)] = &[
        ("OEBPS/images/a.png", Some(&png)),
        ("OEBPS/images/fake.png", Some(b"<script>alert(1)</script>")),
        ("OEBPS/images/zeros.png", Some(&zeros)),
        ("OEBPS/text/long.xhtml", Some(&long)),
        ("OEBPS/evil.txt", Some(b"escaped")),
    ];
    // One member is stored under a name that climbs out of any folder.
    pack(
        &root.join("book.epub"),
        changes,
        &["-s", ",^OEBPS/evil,../../evil,"],
    );
    fs::write(root.join("broken.epub"), "not an archive").unwrap();
    fs::write(root.join("notes.pdf"), "%PDF").unwrap();
    let mut files = HashMap::new();
    for path in ["book.epub", "broken.epub", "notes.pdf", "../book.epub"] {
        let file = Uuid::new_v4();
        sqlx::query("INSERT INTO book_files(id,book_id,relative_path) VALUES ($1,$2,$3)")
            .bind(file)
            .bind(id)
            .bind(path)
            .execute(&db)
            .await?;
        files.insert(path, file);
    }
    let shape = async |path: &str| {
        structure(user(), State(db.clone()), Path(files[path]))
            .await
            .map(|reply| reply.status())
            .map_err(|(status, _)| status)
    };
    assert_eq!(shape("book.epub").await, Ok(StatusCode::OK));
    assert_eq!(
        shape("broken.epub").await,
        Err(StatusCode::UNPROCESSABLE_ENTITY)
    );
    for path in ["notes.pdf", "../book.epub"] {
        assert_eq!(shape(path).await, Err(StatusCode::NOT_FOUND), "{path}");
    }
    let book = files["book.epub"];
    let words = async |path: &str| {
        text(user(), State(db.clone()), Path((book, path.to_owned())))
            .await
            .map(|Json(reply)| reply["text"].as_str().unwrap().to_owned())
            .map_err(|(status, _)| status)
    };
    let chapter = words("OEBPS/text/one harbour.xhtml").await.unwrap();
    assert!(chapter.contains("The harbour woke slowly."));
    assert_eq!(
        words("OEBPS/text/long.xhtml").await,
        Err(StatusCode::PAYLOAD_TOO_LARGE)
    );
    for path in [
        "../../../../etc/passwd",
        "/etc/passwd",
        "OEBPS/../mimetype",
        "OEBPS/text/*",
        "OEBPS",
        "",
    ] {
        assert_eq!(words(path).await, Err(StatusCode::NOT_FOUND), "{path}");
    }
    let picture = async |path: &str| {
        let reply = image(user(), State(db.clone()), Path((book, path.to_owned())))
            .await
            .map_err(|(status, _)| status)?;
        let headers = reply.headers().clone();
        let body = to_bytes(reply.into_body(), 1 << 22).await.unwrap();
        Ok::<_, StatusCode>((headers, body))
    };
    let (headers, body) = picture("OEBPS/images/a.png").await.unwrap();
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CACHE_CONTROL], pages::CACHED);
    assert_eq!(body, png);
    // An SVG can hold scripts, so it may not run them when opened on its own.
    let (headers, _) = picture("OEBPS/images/map.svg").await.unwrap();
    assert_eq!(headers[header::CONTENT_TYPE], "image/svg+xml");
    let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(policy.contains("default-src 'none'") && policy.contains("sandbox"));
    // Neither markup nor a script leaves as something the browser would run.
    for path in ["OEBPS/images/fake.png", "OEBPS/text/hostile.xhtml"] {
        let error = picture(path).await.unwrap_err();
        assert_eq!(error, StatusCode::UNPROCESSABLE_ENTITY, "{path}");
    }
    let huge = picture("OEBPS/images/zeros.png").await.unwrap_err();
    assert_eq!(huge, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(!dir.path().join("evil.txt").exists());
    db.close().await;
    Ok(())
}
