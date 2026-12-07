use std::collections::VecDeque;
use std::marker::PhantomData;

use crate::entity::{read, select_list};
use crate::{Dialect, Entity, Error, Executor, SqlType, Tracked, Value};

/// Quotes an SQL identifier.
pub fn quote(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

/// The parameters of a query being built, in the dialect of its executor.
struct Params {
    dialect: Dialect,
    values: Vec<Value>,
}

impl Params {
    fn new(dialect: Dialect) -> Params {
        Params {
            dialect,
            values: vec![],
        }
    }

    /// Adds a parameter, and returns its placeholder.
    fn push(&mut self, value: Value) -> String {
        self.values.push(value);
        self.dialect.param(self.values.len())
    }
}

/// A column of the table of `E`, holding values of type `T`.
///
/// `#[ergol]` generates one constant per column, in a module named after the struct:
/// `user::age` is a `Column<User, Option<i32>>`. Filters built from it can only be used in queries
/// on `User`, with values that convert into `Option<i32>`.
pub struct Column<E, T> {
    name: &'static str,
    _marker: PhantomData<fn() -> (E, T)>,
}

impl<E, T> Clone for Column<E, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<E, T> Copy for Column<E, T> {}

impl<E, T> Column<E, T> {
    /// The column named `name`. Used by the generated code, whose constants check the types.
    pub const fn new(name: &'static str) -> Column<E, T> {
        Column {
            name,
            _marker: PhantomData,
        }
    }

    /// The name of the column.
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Sorts by this column, in ascending order.
    pub fn asc(self) -> OrderBy<E> {
        OrderBy::new(self.name, "ASC")
    }

    /// Sorts by this column, in descending order.
    pub fn desc(self) -> OrderBy<E> {
        OrderBy::new(self.name, "DESC")
    }
}

impl<E, T: SqlType> Column<E, T> {
    fn compare(self, operator: &'static str, value: impl Into<T>) -> Filter<E> {
        Filter::new(Node::Compare {
            column: self.name,
            operator,
            value: value.into().to_value(),
        })
    }

    /// Keeps the rows whose value is `value`. On an optional column, `None` keeps the nulls
    /// (`IS NOT DISTINCT FROM`, which unlike `=` cannot use an index).
    pub fn eq(self, value: impl Into<T>) -> Filter<E> {
        self.compare(
            if T::column_type().nullable {
                "IS NOT DISTINCT FROM"
            } else {
                "="
            },
            value,
        )
    }

    /// Keeps the rows whose value is not `value`. On an optional column, nulls are different
    /// from any other value (`IS DISTINCT FROM`).
    pub fn ne(self, value: impl Into<T>) -> Filter<E> {
        self.compare(
            if T::column_type().nullable {
                "IS DISTINCT FROM"
            } else {
                "<>"
            },
            value,
        )
    }

    /// Keeps the rows whose value is lower than `value`.
    pub fn lt(self, value: impl Into<T>) -> Filter<E> {
        self.compare("<", value)
    }

    /// Keeps the rows whose value is lower than or equal to `value`.
    pub fn le(self, value: impl Into<T>) -> Filter<E> {
        self.compare("<=", value)
    }

    /// Keeps the rows whose value is greater than `value`.
    pub fn gt(self, value: impl Into<T>) -> Filter<E> {
        self.compare(">", value)
    }

    /// Keeps the rows whose value is greater than or equal to `value`.
    pub fn ge(self, value: impl Into<T>) -> Filter<E> {
        self.compare(">=", value)
    }

    /// Keeps the rows whose value is one of `values`.
    pub fn is_in(self, values: impl IntoIterator<Item = impl Into<T>>) -> Filter<E> {
        let values = values.into_iter().map(|v| v.into().to_value());
        Filter::new(Node::In {
            column: self.name,
            values: values.collect(),
        })
    }
}

impl<E> Column<E, String> {
    /// Keeps the rows whose value matches the SQL pattern `pattern` (`%` for any string, `_`
    /// for any character, `\` to escape them).
    pub fn like(self, pattern: impl Into<String>) -> Filter<E> {
        self.like_node(pattern.into(), false)
    }

    /// Case insensitive `like`. SQLite only ignores the case of ASCII letters.
    pub fn ilike(self, pattern: impl Into<String>) -> Filter<E> {
        self.like_node(pattern.into(), true)
    }

    fn like_node(self, pattern: String, insensitive: bool) -> Filter<E> {
        Filter::new(Node::Like {
            column: self.name,
            pattern,
            insensitive,
        })
    }
}

/// The SQLite `GLOB` pattern (case sensitive, unlike its `LIKE`) of a `LIKE` pattern.
fn glob(pattern: &str) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        let literal = match c {
            '%' => {
                out.push('*');
                continue;
            }
            '_' => {
                out.push('?');
                continue;
            }
            '\\' => match chars.next() {
                Some(c) => c,
                None => break,
            },
            c => c,
        };
        match literal {
            '*' | '?' | '[' => out.extend(['[', literal, ']']),
            c => out.push(c),
        }
    }
    out
}

impl<E, T> Column<E, Option<T>> {
    /// Keeps the rows whose value is `NULL`.
    pub fn is_null(self) -> Filter<E> {
        Filter::new(Node::Null {
            column: self.name,
            negated: false,
        })
    }

    /// Keeps the rows whose value is not `NULL`.
    pub fn is_not_null(self) -> Filter<E> {
        Filter::new(Node::Null {
            column: self.name,
            negated: true,
        })
    }
}

/// A condition on the rows of `E`, built from its columns and combined with `and`, `or` and `!`.
pub struct Filter<E> {
    node: Node,
    _marker: PhantomData<fn() -> E>,
}

enum Node {
    Compare {
        column: &'static str,
        operator: &'static str,
        value: Value,
    },
    In {
        column: &'static str,
        values: Vec<Value>,
    },
    Like {
        column: &'static str,
        pattern: String,
        insensitive: bool,
    },
    Null {
        column: &'static str,
        negated: bool,
    },
    And(Box<Node>, Box<Node>),
    Or(Box<Node>, Box<Node>),
    Not(Box<Node>),
}

impl<E> Filter<E> {
    fn new(node: Node) -> Filter<E> {
        Filter {
            node,
            _marker: PhantomData,
        }
    }

    /// Keeps the rows matching both filters.
    pub fn and(self, other: Filter<E>) -> Filter<E> {
        Filter::new(Node::And(Box::new(self.node), Box::new(other.node)))
    }

    /// Keeps the rows matching at least one of the filters.
    pub fn or(self, other: Filter<E>) -> Filter<E> {
        Filter::new(Node::Or(Box::new(self.node), Box::new(other.node)))
    }
}

impl<E> std::ops::Not for Filter<E> {
    type Output = Filter<E>;

    fn not(self) -> Filter<E> {
        Filter::new(Node::Not(Box::new(self.node)))
    }
}

impl<E: Entity> Filter<E> {
    fn render(&self, params: &mut Params) -> String {
        self.node.render(E::TABLE, params)
    }
}

impl Node {
    fn render(&self, table: &str, params: &mut Params) -> String {
        let column = |c: &str| format!("{}.{}", quote(table), quote(c));
        match self {
            Node::Compare {
                column: c,
                operator,
                value,
            } => format!("{} {operator} {}", column(c), params.push(value.clone())),
            Node::In { values, .. } if values.is_empty() => "FALSE".into(),
            Node::In { column: c, values } => {
                let values = values.iter().map(|v| params.push(v.clone()));
                format!(
                    "{} IN ({})",
                    column(c),
                    values.collect::<Vec<_>>().join(", ")
                )
            }
            Node::Like {
                column: c,
                pattern,
                insensitive,
            } => match (params.dialect, insensitive) {
                (Dialect::Postgres, false) => {
                    format!(
                        "{} LIKE {}",
                        column(c),
                        params.push(Value::Text(pattern.clone()))
                    )
                }
                (Dialect::Postgres, true) => {
                    format!(
                        "{} ILIKE {}",
                        column(c),
                        params.push(Value::Text(pattern.clone()))
                    )
                }
                (Dialect::Sqlite, false) => {
                    format!(
                        "{} GLOB {}",
                        column(c),
                        params.push(Value::Text(glob(pattern)))
                    )
                }
                (Dialect::Sqlite, true) => format!(
                    "{} LIKE {} ESCAPE '\\'",
                    column(c),
                    params.push(Value::Text(pattern.clone()))
                ),
            },
            Node::Null { column: c, negated } => {
                format!(
                    "{} IS {}NULL",
                    column(c),
                    if *negated { "NOT " } else { "" }
                )
            }
            Node::And(a, b) => format!(
                "({} AND {})",
                a.render(table, params),
                b.render(table, params)
            ),
            Node::Or(a, b) => format!(
                "({} OR {})",
                a.render(table, params),
                b.render(table, params)
            ),
            Node::Not(a) => format!("NOT {}", a.render(table, params)),
        }
    }
}

/// A sort order on a column of `E`.
pub struct OrderBy<E> {
    column: &'static str,
    direction: &'static str,
    _marker: PhantomData<fn() -> E>,
}

impl<E> OrderBy<E> {
    fn new(column: &'static str, direction: &'static str) -> OrderBy<E> {
        OrderBy {
            column,
            direction,
            _marker: PhantomData,
        }
    }
}

/// The rows of `E` matching a filter: built without touching the database, then read with
/// `execute`, `first`, `count` or `stream`, deleted with `delete`, or updated with `update`.
pub struct Many<E> {
    filter: Option<Filter<E>>,
    order: Vec<OrderBy<E>>,
    limit: Option<u64>,
    offset: Option<u64>,
    /// `FOR UPDATE`, possibly with `SKIP LOCKED` or `NOWAIT`.
    lock: Option<&'static str>,
}

impl<E: Entity> Default for Many<E> {
    fn default() -> Self {
        Many::new()
    }
}

impl<E: Entity> Many<E> {
    /// Every row, before any filter.
    pub fn new() -> Many<E> {
        Many {
            filter: None,
            order: vec![],
            limit: None,
            offset: None,
            lock: None,
        }
    }

    /// Keeps the rows matching `filter` (and the previous filters, if any).
    pub fn filter(mut self, filter: Filter<E>) -> Many<E> {
        self.filter = Some(match self.filter.take() {
            Some(previous) => previous.and(filter),
            None => filter,
        });
        self
    }

    /// Sorts by `order`, then by the previous orders, if any.
    pub fn order_by(mut self, order: OrderBy<E>) -> Many<E> {
        self.order.push(order);
        self
    }

    /// Keeps at most `limit` rows.
    pub fn limit(mut self, limit: u64) -> Many<E> {
        self.limit = Some(limit);
        self
    }

    /// Skips the first `offset` rows.
    pub fn offset(mut self, offset: u64) -> Many<E> {
        self.offset = Some(offset);
        self
    }

    /// Locks the rows read until the end of the transaction (`FOR UPDATE`): other transactions
    /// wait to update, delete or lock them. Only useful in a transaction. Ignored by SQLite, whose
    /// transactions lock the whole database.
    pub fn for_update(mut self) -> Many<E> {
        self.lock = Some(self.lock.unwrap_or("FOR UPDATE"));
        self
    }

    /// Locks the rows read, skipping those locked by other transactions instead of waiting
    /// (`FOR UPDATE SKIP LOCKED`): to share a queue of rows between workers.
    pub fn skip_locked(mut self) -> Many<E> {
        self.lock = Some("FOR UPDATE SKIP LOCKED");
        self
    }

    /// Locks the rows read, failing instead of waiting if one is locked by another transaction
    /// (`FOR UPDATE NOWAIT`).
    pub fn nowait(mut self) -> Many<E> {
        self.lock = Some("FOR UPDATE NOWAIT");
        self
    }

    /// The query after its `SELECT ... FROM table`, and its parameters.
    fn tail(&self, dialect: Dialect) -> Result<(String, Params), Error> {
        let mut params = Params::new(dialect);
        let mut sql = String::new();
        if let Some(filter) = &self.filter {
            sql.push_str(&format!(" WHERE {}", filter.render(&mut params)));
        }
        if !self.order.is_empty() {
            let order = self
                .order
                .iter()
                .map(|o| format!("{}.{} {}", quote(E::TABLE), quote(o.column), o.direction));
            sql.push_str(&format!(
                " ORDER BY {}",
                order.collect::<Vec<_>>().join(", ")
            ));
        }
        match (self.limit, self.offset, dialect) {
            (Some(limit), _, _) => sql.push_str(&format!(" LIMIT {limit}")),
            // SQLite has no OFFSET without LIMIT.
            (None, Some(_), Dialect::Sqlite) => sql.push_str(" LIMIT -1"),
            _ => (),
        }
        if let Some(offset) = self.offset {
            sql.push_str(&format!(" OFFSET {offset}"));
        }
        sql.push_str(&lock(self.lock, dialect));
        Ok((sql, params))
    }

    /// Fetches the matching rows.
    pub async fn execute<'db>(self, db: &'db impl Executor) -> Result<Vec<Tracked<'db, E>>, Error> {
        let (tail, params) = self.tail(db.dialect())?;
        let query = format!(
            "SELECT {} FROM {}{tail}",
            select_list::<E>(),
            quote(E::TABLE)
        );
        read(db.query(&query, params.values).await?, db)
    }

    /// The first matching row.
    pub async fn first<'db>(
        self,
        db: &'db impl Executor,
    ) -> Result<Option<Tracked<'db, E>>, Error> {
        Ok(self.limit(1).execute(db).await?.pop())
    }

    /// The number of matching rows (ignoring the order, limit, offset and lock).
    pub async fn count(mut self, db: &impl Executor) -> Result<i64, Error> {
        (self.order, self.limit, self.offset, self.lock) = (vec![], None, None, None);
        let (tail, params) = self.tail(db.dialect())?;
        let query = format!("SELECT COUNT(*) FROM {}{tail}", quote(E::TABLE));
        let rows = db.query(&query, params.values).await?;
        let count = rows
            .into_iter()
            .next()
            .and_then(|row| row.into_iter().next());
        count.unwrap_or(Value::Null).into_i64()
    }

    /// Deletes the matching rows, returning how many were deleted.
    pub async fn delete(self, db: &impl Executor) -> Result<u64, Error> {
        if !self.order.is_empty() || self.limit.is_some() || self.offset.is_some() {
            return Err(Error::Unsupported(
                "cannot delete with order_by, limit or offset",
            ));
        }
        let mut params = Params::new(db.dialect());
        let filter = self
            .filter
            .as_ref()
            .map(|f| format!(" WHERE {}", f.render(&mut params)));
        let query = format!(
            "DELETE FROM {}{}",
            quote(E::TABLE),
            filter.unwrap_or_default()
        );
        db.execute(&query, params.values).await
    }

    /// Starts an update of the matching rows; `execute` returns how many were updated.
    pub fn update(self) -> Update<E> {
        let unsupported = (!self.order.is_empty() || self.limit.is_some() || self.offset.is_some())
            .then_some("cannot update with order_by, limit or offset");
        Update {
            filter: self.filter,
            sets: vec![],
            expect_one: false,
            unsupported,
        }
    }

    /// Reads the matching rows page by page, in primary key order.
    ///
    /// Each page is a separate query (`WHERE id > <last id read> ORDER BY id LIMIT <page size>`),
    /// so no transaction is needed and the connection is free between pages: the rows can be
    /// saved, or other queries run, on the same connection while reading. Pages are not read from
    /// a single snapshot: rows inserted after the last row read are seen, rows deleted before they
    /// are reached are not, and no row is read twice. Stream inside a `REPEATABLE READ`
    /// transaction to read a single snapshot.
    ///
    /// The order is always the primary key, so `order_by` and `offset` are refused.
    pub fn stream<X: Executor>(self, db: &X) -> Result<Rows<'_, E, X>, Error> {
        if !self.order.is_empty() || self.offset.is_some() {
            return Err(Error::Unsupported(
                "a stream is ordered by primary key: remove order_by and offset",
            ));
        }
        Ok(Rows {
            remaining: self.limit,
            select: self,
            db,
            page: VecDeque::new(),
            page_size: 500,
            last: None,
            done: false,
        })
    }
}

/// The row of `E` with a given primary key or unique value, possibly absent: built without
/// touching the database, then read with `fetch`, deleted with `delete`, or updated with `update`.
pub struct One<E> {
    filter: Filter<E>,
    lock: Option<&'static str>,
}

impl<E: Entity> One<E> {
    /// The row matching `filter`, which must select at most one row.
    pub fn new(filter: Filter<E>) -> One<E> {
        One { filter, lock: None }
    }

    /// Locks the row when fetching it: see [`Many::for_update`].
    pub fn for_update(mut self) -> One<E> {
        self.lock = Some(self.lock.unwrap_or("FOR UPDATE"));
        self
    }

    /// See [`Many::skip_locked`]: `fetch` gives `None` if the row is locked.
    pub fn skip_locked(mut self) -> One<E> {
        self.lock = Some("FOR UPDATE SKIP LOCKED");
        self
    }

    /// See [`Many::nowait`].
    pub fn nowait(mut self) -> One<E> {
        self.lock = Some("FOR UPDATE NOWAIT");
        self
    }

    /// The row with primary key `id`.
    pub fn with_id(id: E::Id) -> One<E> {
        One::new(Column::<E, E::Id>::new(E::COLUMNS[0]).eq(id))
    }

    /// Fetches the row, or `None` if it does not exist.
    pub async fn fetch<'db>(
        self,
        db: &'db impl Executor,
    ) -> Result<Option<Tracked<'db, E>>, Error> {
        Many {
            lock: self.lock,
            ..Many::new()
        }
        .filter(self.filter)
        .first(db)
        .await
    }

    /// Returns [`Error::NotFound`] if the row does not exist.
    pub async fn delete(self, db: &impl Executor) -> Result<(), Error> {
        match Many::new().filter(self.filter).delete(db).await? {
            0 => Err(Error::NotFound),
            _ => Ok(()),
        }
    }

    /// Starts an update of the row; `execute` returns [`Error::NotFound`] if it does not exist.
    pub fn update(self) -> Update<E> {
        Update {
            filter: Some(self.filter),
            sets: vec![],
            expect_one: true,
            unsupported: None,
        }
    }
}

/// An `UPDATE` of rows of `E`, built from a [`One`] or a [`Many`].
pub struct Update<E> {
    filter: Option<Filter<E>>,
    sets: Vec<(&'static str, Value)>,
    /// Whether no row updated is an error.
    expect_one: bool,
    unsupported: Option<&'static str>,
}

impl<E: Entity> Update<E> {
    /// Sets `column` to `value`, replacing a previous value for the same column.
    pub fn set<T: SqlType>(mut self, column: Column<E, T>, value: impl Into<T>) -> Update<E> {
        self.sets.retain(|(c, _)| *c != column.name());
        self.sets.push((column.name(), value.into().to_value()));
        self
    }

    /// Runs the update, returning how many rows were updated.
    pub async fn execute(self, db: &impl Executor) -> Result<u64, Error> {
        if let Some(reason) = self.unsupported {
            return Err(Error::Unsupported(reason));
        }
        if self.sets.is_empty() {
            return Ok(0);
        }
        let mut params = Params::new(db.dialect());
        let mut sets = vec![];
        for (column, value) in &self.sets {
            sets.push(format!(
                "{} = {}",
                quote(column),
                params.push(value.clone())
            ));
        }
        let filter = self
            .filter
            .as_ref()
            .map(|f| format!(" WHERE {}", f.render(&mut params)));
        let query = format!(
            "UPDATE {} SET {}{}",
            quote(E::TABLE),
            sets.join(", "),
            filter.unwrap_or_default()
        );
        match db.execute(&query, params.values).await? {
            0 if self.expect_one => Err(Error::NotFound),
            n => Ok(n),
        }
    }
}

/// The rows of a [`Many::stream`], read page by page.
///
/// ```ignore
/// let mut users = User::select().stream(&db)?;
/// while let Some(user) = users.next().await {
///     let mut user = user?;
///     user.age = Some(30);
///     user.save(&db).await?;
/// }
/// ```
pub struct Rows<'a, E: Entity, X> {
    select: Many<E>,
    db: &'a X,
    page: VecDeque<Tracked<'a, E>>,
    page_size: u64,
    /// The primary key of the last row read, from which the next page starts.
    last: Option<E::Id>,
    remaining: Option<u64>,
    done: bool,
}

impl<'a, E: Entity, X: Executor> Rows<'a, E, X> {
    /// The number of rows read by each query (500 by default).
    pub fn page_size(mut self, page_size: u64) -> Self {
        self.page_size = page_size.max(1);
        self
    }

    /// The next row, `None` when every row was read.
    pub async fn next(&mut self) -> Option<Result<Tracked<'a, E>, Error>> {
        if self.page.is_empty()
            && !self.done
            && let Err(e) = self.fetch_page().await
        {
            self.done = true;
            return Some(Err(e));
        }
        self.page.pop_front().map(Ok)
    }

    async fn fetch_page(&mut self) -> Result<(), Error> {
        let size = self
            .remaining
            .map_or(self.page_size, |r| r.min(self.page_size));
        if size == 0 {
            self.done = true;
            return Ok(());
        }

        let mut params = Params::new(self.db.dialect());
        let mut conditions = vec![];
        if let Some(filter) = &self.select.filter {
            conditions.push(filter.render(&mut params));
        }
        let key = format!("{}.{}", quote(E::TABLE), quote(E::COLUMNS[0]));
        if let Some(last) = &self.last {
            conditions.push(format!("{key} > {}", params.push(last.to_value())));
        }
        let filter = match conditions.is_empty() {
            true => String::new(),
            false => format!(" WHERE {}", conditions.join(" AND ")),
        };
        let query = format!(
            "SELECT {} FROM {}{filter} ORDER BY {key} LIMIT {size}{}",
            select_list::<E>(),
            quote(E::TABLE),
            lock(self.select.lock, params.dialect),
        );
        let rows = read(self.db.query(&query, params.values).await?, self.db)?;

        let read = rows.len() as u64;
        self.page.extend(rows);
        self.last = self.page.back().map(|e| e.id().clone());
        self.remaining = self.remaining.map(|r| r - read);
        self.done = read < size;
        Ok(())
    }
}

/// The lock of a query, after a space. SQLite has no row locks, and needs none: a transaction
/// locks the whole database from its start (see [`sqlite::Transaction`](crate::sqlite)), so the
/// rows it reads are not locked by another one.
fn lock(lock: Option<&'static str>, dialect: Dialect) -> String {
    match (lock, dialect) {
        (Some(lock), Dialect::Postgres) => format!(" {lock}"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn glob() {
        assert_eq!(super::glob(r"a%b_c\%\_*?[d\\"), r"a*b?c%_[*][?][[]d\");
        assert_eq!(super::glob(r"trailing\"), "trailing");
    }
}
