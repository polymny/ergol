# Many-to-many relationships

A many-to-many relationship is a field marked `#[many_to_many]`:

```rust
use ergol::prelude::*;

#[ergol]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
}

#[ergol]
pub struct Project {
    #[id] pub id: i32,
    pub name: String,
    #[many_to_many(visible_projects)] pub authorized_users: User,
}
# fn main() {}
```

The field is not a column of `projects`: the links are stored in a join table,
`projects_authorized_users`, whose columns `project_id` and `authorized_user_id` reference both
tables. The name in the attribute, `visible_projects`, is the method generated on `User` to go the
other way round.

Both sides get a method to read the linked rows, one to add a link and one to remove it. Unlike
the other queries, they take the connection directly:

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[ergol]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
# }
#
# #[ergol]
# pub struct Project {
#     #[id] pub id: i32,
#     pub name: String,
#     #[many_to_many(visible_projects)] pub authorized_users: User,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_many_to_many CASCADE; CREATE SCHEMA book_many_to_many; SET search_path TO book_many_to_many").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let thomas = User::create("thomas").save(&db).await?;
let nicolas = User::create("nicolas").save(&db).await?;
let first = Project::create("first project").save(&db).await?;
let second = Project::create("second project").save(&db).await?;

// Thomas can access the first project.
first.add_authorized_user(&thomas, &db).await?;

// The other way round.
nicolas.add_visible_project(&first, &db).await?;
thomas.add_visible_project(&second, &db).await?;

// The projects a user can see, and the users of a project.
let projects = thomas.visible_projects(&db).await?;
assert_eq!(projects.len(), 2);
let users = first.authorized_users(&db).await?;
assert_eq!(users.len(), 2);

// Removing a link returns whether there was one.
assert!(first.remove_authorized_user(&thomas, &db).await?);
assert!(!nicolas.remove_visible_project(&second, &db).await?);
# Ok(())
# }
```

Deleting a user or a project deletes its links.

## Extra columns

A link can hold extra values: the types after the name in the attribute are extra columns of the
join table, named after their type in snake case. Here, each user has a role in a project:

```rust
use ergol::prelude::*;

#[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
pub enum Role {
    Admin,
    Write,
    Read,
}

#[ergol]
pub struct User {
    #[id] pub id: i32,
    #[unique] pub username: String,
}

#[ergol]
pub struct Project {
    #[id] pub id: i32,
    pub name: String,
    #[many_to_many(projects, Role)] pub users: User,
}
# fn main() {}
```

The `add` methods then take the role, and the linked rows come with it. Adding a link that already
exists updates its extra values.

```rust,standalone_crate
# use ergol::prelude::*;
#
# #[derive(DbEnum, Debug, Clone, Copy, PartialEq)]
# pub enum Role {
#     Admin,
#     Write,
#     Read,
# }
#
# #[ergol]
# pub struct User {
#     #[id] pub id: i32,
#     #[unique] pub username: String,
# }
#
# #[ergol]
# pub struct Project {
#     #[id] pub id: i32,
#     pub name: String,
#     #[many_to_many(projects, Role)] pub users: User,
# }
# #[tokio::main]
# async fn main() -> Result<(), ergol::Error> {
# let url = std::env::var("DATABASE_URL").expect("the book examples need DATABASE_URL");
# let sqlite = url.starts_with("sqlite:");
# let db = ergol::connect(if sqlite { "sqlite::memory:" } else { &url }).await?;
# if !sqlite { db.batch_execute("DROP SCHEMA IF EXISTS book_extra_columns CASCADE; CREATE SCHEMA book_extra_columns; SET search_path TO book_extra_columns").await?; }
# db.batch_execute(&ergol::schema::Schema::current().create(db.dialect())).await?;
let thomas = User::create("thomas").save(&db).await?;
let nicolas = User::create("nicolas").save(&db).await?;
let project = Project::create("ergol").save(&db).await?;

project.add_user(&thomas, Role::Admin, &db).await?;
nicolas.add_project(&project, Role::Read, &db).await?;

for (user, role) in project.users(&db).await? {
    println!("{} has {role:?} rights on {}", user.username, project.name);
}

// Nicolas can now write.
project.add_user(&nicolas, Role::Write, &db).await?;
let (_, role) = &nicolas.projects(&db).await?[0];
assert_eq!(*role, Role::Write);
# Ok(())
# }
```
