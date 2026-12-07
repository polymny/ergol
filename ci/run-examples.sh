#!/bin/sh
# Runs every example against the database of DATABASE_URL, which it wipes before each one, then
# those that can on SQLite. The Rocket examples are started, queried, then stopped.
set -eu
: "${DATABASE_URL:?set DATABASE_URL to a database the examples can wipe}"
cd "$(dirname "$0")/.."
target="${CARGO_TARGET_DIR:-$PWD/target}"

wipe() {
    psql "$DATABASE_URL" -q -c 'DROP SCHEMA public CASCADE; CREATE SCHEMA public;'
}

# Prints the body of a request, failing if the response is not a success (retried while the
# server starts).
get() {
    body=$(curl -sSf --retry 30 --retry-delay 1 --retry-connrefused "$@" -H 'Content-Type: application/json')
    echo "$body"
}

cargo build --quiet --workspace --locked

for example in many-to-one one-to-one many-to-many many-to-many-extra query tour; do
    echo "::group::$example"
    wipe
    cargo run --quiet --locked -p "$example"
    echo "::endgroup::"
done

echo "::group::basic"
wipe
(cd examples/basic && cargo run --quiet --locked --bin basic-ergol -- migrate && cargo run --quiet --locked --bin basic)
echo "::endgroup::"

# Starts the Rocket example `$1` (its directory and binary) in the background, on the database of
# the URL `$2`, which replaces the one of its Rocket.toml.
serve() {
    (cd "examples/$1" && ROCKET_DATABASES="{db={url=\"$2\"}}" exec "$target/debug/$3") &
    server=$!
}

stop() {
    kill "$server"
    wait "$server" || true
}

# The Rocket examples, on the database of the URL `$1` (`$2` names it).
rocket_examples() {
    echo "::group::rocket ($2)"
    serve rocket "$1" rocket-example
    get http://127.0.0.1:8000/add-item/apple/3
    get http://127.0.0.1:8000/ | grep -q 'apple: 3'
    stop
    echo "::endgroup::"

    echo "::group::rocket_api ($2)"
    (cd examples/rocket_api && DATABASE_URL="$1" cargo run --quiet --locked --bin rocket-api-ergol -- migrate)
    serve rocket_api "$1" rocket-api
    get -X POST -d '{"username":"thomas","age":28}' http://127.0.0.1:8000/users
    get -X PATCH -d '29' http://127.0.0.1:8000/users/1/age
    get 'http://127.0.0.1:8000/users?min_age=18' | grep -q '"age":29'
    stop
    echo "::endgroup::"
}

wipe
rocket_examples "$DATABASE_URL" Postgres

# The examples that connect with `ergol::connect` run on SQLite too.
sqlite=$(mktemp -d)
echo "::group::tour (SQLite)"
DATABASE_URL="sqlite:$sqlite/tour.sqlite" cargo run --quiet --locked -p tour
echo "::endgroup::"

echo "::group::basic (SQLite)"
basic_url="sqlite:$sqlite/basic.sqlite"
(cd examples/basic && DATABASE_URL="$basic_url" cargo run --quiet --locked --bin basic-ergol -- migrate \
    && DATABASE_URL="$basic_url" cargo run --quiet --locked --bin basic)
echo "::endgroup::"
rocket_examples "sqlite://$sqlite/rocket.sqlite" SQLite
rm -r "$sqlite"

echo "every example ran"
