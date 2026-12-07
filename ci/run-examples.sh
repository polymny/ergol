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

echo "::group::rocket"
wipe
(cd examples/rocket && exec "$target/debug/rocket-example") &
server=$!
get http://127.0.0.1:8000/add-item/apple/3
get http://127.0.0.1:8000/ | grep -q 'apple: 3'
kill "$server"
wait "$server" || true
echo "::endgroup::"

echo "::group::rocket_api"
wipe
(cd examples/rocket_api && cargo run --quiet --locked --bin rocket-api-ergol -- migrate)
(cd examples/rocket_api && exec "$target/debug/rocket-api") &
server=$!
get -X POST -d '{"username":"thomas","age":28}' http://127.0.0.1:8000/users
get -X PATCH -d '29' http://127.0.0.1:8000/users/1/age
get 'http://127.0.0.1:8000/users?min_age=18' | grep -q '"age":29'
kill "$server"
wait "$server" || true
echo "::endgroup::"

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
rm -r "$sqlite"

echo "every example ran"
