use serde_json::{Value, json};
use sqlx::{Connection, PgConnection};
use uuid::Uuid;

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL pointing to a migrated Hamster test database"]
async fn distinguishes_library_from_bibliography() -> Result<(), sqlx::Error> {
    let url = std::env::var("TEST_DATABASE_URL").expect("set TEST_DATABASE_URL");
    let mut db = PgConnection::connect(&url).await?;
    let mut tx = db.begin().await?;
    sqlx::raw_sql(
        r#"
        SET LOCAL search_path TO pg_temp, pg_catalog;
        CREATE TEMP TABLE authors (LIKE public.authors INCLUDING DEFAULTS);
        CREATE TEMP TABLE books (LIKE public.books INCLUDING DEFAULTS);
        CREATE TEMP TABLE book_files (LIKE public.book_files INCLUDING DEFAULTS);
        CREATE TEMP TABLE root_folders (LIKE public.root_folders INCLUDING DEFAULTS);
        CREATE TEMP TABLE quality_profiles (LIKE public.quality_profiles INCLUDING DEFAULTS);
        INSERT INTO authors (name, monitored, created_at) VALUES
          ('Active',false,now()), ('Following',true,now()), ('Hidden',false,now());
        INSERT INTO books (author_id,title,has_file,requested,created_at)
          SELECT id,t,owned,wanted,now() FROM authors CROSS JOIN
          (VALUES ('A',true,true),('B',false,true),('C',false,false)) AS b(t,owned,wanted)
          WHERE name='Active';
        INSERT INTO book_files (book_id,relative_path,format,size_bytes,created_at)
          SELECT id,'example.epub','epub',5678,now() FROM books WHERE title='A';
    "#,
    )
    .execute(&mut *tx)
    .await?;
    let authors: Vec<Value> = sqlx::query_scalar(include_str!("../src/authors.sql"))
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(authors.len(), 2);
    assert_eq!(authors[0]["name"], "Active");
    assert_eq!(authors[0]["ownedBookCount"], 1);
    assert_eq!(authors[0]["requestedBookCount"], 1);
    assert_eq!(authors[1]["bookCount"], 0);
    let id: Uuid = serde_json::from_value(authors[0]["id"].clone()).unwrap();
    let author: Value = sqlx::query_scalar(include_str!("../src/author.sql"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(author["books"].as_array().unwrap().len(), 3);
    let books = include_str!("../src/books.sql");
    let library: Vec<Value> = sqlx::query_scalar(books)
        .bind(None::<Uuid>)
        .bind(id)
        .bind(true)
        .fetch_all(&mut *tx)
        .await?;
    assert_eq!(library.len(), 2);
    assert_eq!(library[0]["file"]["path"], "example.epub");
    assert_eq!(library[1]["file"], Value::Null);
    let book_id: Uuid = serde_json::from_value(library[0]["id"].clone()).unwrap();
    let book: Value = sqlx::query_scalar(books)
        .bind(book_id)
        .bind(None::<Uuid>)
        .bind(false)
        .fetch_one(&mut *tx)
        .await?;
    assert_eq!(book["author"]["id"], json!(id));
    assert_eq!(book["bookFile"]["size"], 5678);
    tx.rollback().await
}
