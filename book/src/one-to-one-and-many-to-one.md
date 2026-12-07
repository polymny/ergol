# One-to-one and many-to-one relationships

Let's say a user can have projects. The `#[many_to_one]` attribute makes a field a reference to
another table:

```rust
use ergol::prelude::*;

#[ergol]
#[derive(Debug)]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
}

#[ergol]
#[derive(Debug)]
pub struct Project {
    #[id] pub id: i32,
    pub name: String,
    #[many_to_one(projects)] pub owner: User,
}
# fn main() {}
```

The `owner` column holds the id of a user (`REFERENCES "users" ("id")`), and the field becomes a
`ManyToOne<User>`. The name in the attribute, `projects`, is the method generated on `User` to go
the other way round; it is optional.

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[ergol]
# #[derive(Debug)]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
# }
#
# #[ergol]
# #[derive(Debug)]
# pub struct Project {
#     #[id] pub id: i32,
#     pub name: String,
#     #[many_to_one(projects)] pub owner: User,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_many_to_one CASCADE; CREATE SCHEMA book_many_to_one; SET search_path TO book_many_to_one").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let thomas = User::create("thomas").save(&db).await?;
let nicolas = User::create("nicolas").save(&db).await?;

// A reference is created from the referenced row.
let mut project = Project::create("ergol", &thomas).save(&db).await?;
Project::create("polymny", &thomas).save(&db).await?;

// `project.owner()` is a `user::One`, and `thomas.projects()` a `project::Many`: they are
// queries like the others.
let owner = project.owner().fetch(&db).await?.unwrap();
assert_eq!(owner.username, "thomas");
assert_eq!(thomas.projects().count(&db).await?, 2);
let ergol = thomas.projects().filter(project::name.eq("ergol")).first(&db).await?;
assert!(ergol.is_some());

// The reference is a column: it can be changed, filtered on, or updated without loading.
project.owner = (&nicolas).into();
project.save(&db).await?;
assert_eq!(Project::by_owner(&nicolas).count(&db).await?, 1);
Project::by_owner(&thomas).set_owner(&nicolas).execute(&db).await?;

// Updates the owner without loading it.
project.owner().set_username("nico").execute(&db).await?;
# Ok(())
# }
```

## One-to-one

`#[one_to_one]` is the same, with a `UNIQUE` constraint on the column: a user has at most one
profile, so `user.profile()` is a `profile::One`.

```rust
# use ergol::prelude::*;
# #[ergol]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
# }
#[ergol]
pub struct Profile {
    #[id] pub id: i32,
    #[one_to_one(profile)] pub user: User,
    pub bio: String,
}
# fn main() {}
```

```rust,standalone_crate
# use ergol::prelude::*;
# #[ergol]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
# }
# #[ergol]
# pub struct Profile {
#     #[id] pub id: i32,
#     #[one_to_one(profile)] pub user: User,
#     pub bio: String,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_one_to_one CASCADE; CREATE SCHEMA book_one_to_one; SET search_path TO book_one_to_one").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let thomas = User::create("thomas").save(&db).await?;
assert!(thomas.profile().fetch(&db).await?.is_none());

Profile::create(&thomas, "Rust and Postgres").save(&db).await?;
let profile = thomas.profile().fetch(&db).await?.unwrap();
assert_eq!(profile.bio, "Rust and Postgres");

// `Profile::by_user` is a `One`, since the column is unique.
assert!(Profile::by_user(&thomas).fetch(&db).await?.is_some());
# Ok(())
# }
```

## Optional references

A reference can be optional:

```rust
# use ergol::prelude::*;
#[ergol]
pub struct Category {
    #[id] pub id: i32,
    pub name: String,
}

#[ergol]
pub struct Project {
    #[id] pub id: i32,
    pub name: String,
    #[many_to_one] pub category: Option<Category>,
}
# fn main() {}
```

The field is then an `Option<ManyToOne<Category>>`, and `create` and `set_category` take either a
category or `None`. There is no `project.category()` method, since there may be no category: use
the field itself, whose `fetch` reads the referenced row.

```rust,standalone_crate
# use ergol::prelude::*;
# #[ergol]
# pub struct Category {
#     #[id] pub id: i32,
#     pub name: String,
# }
#
# #[ergol]
# pub struct Project {
#     #[id] pub id: i32,
#     pub name: String,
#     #[many_to_one] pub category: Option<Category>,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_optional CASCADE; CREATE SCHEMA book_optional; SET search_path TO book_optional").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let rust = Category::create("rust").save(&db).await?;
let ergol = Project::create("ergol", &rust).save(&db).await?;
Project::create("misc", None).save(&db).await?;

let category = ergol.category.as_ref().unwrap().fetch(&db).await?;
assert_eq!(category.unwrap().name, "rust");
assert_eq!(Project::by_category(None).count(&db).await?, 1);

// Deleting the category clears the reference.
rust.delete(&db).await?;
let ergol = Project::by_id(ergol.id).fetch(&db).await?.unwrap();
assert!(ergol.category.is_none());
# Ok(())
# }
```

## Deleting referenced rows

When a referenced row is deleted, the rows that reference it are deleted too
(`ON DELETE CASCADE`), or their reference is cleared if it is optional (`ON DELETE SET NULL`).
Deleting a user deletes their projects and their profile.
