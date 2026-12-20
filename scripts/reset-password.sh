#!/usr/bin/env bash
# Reset one account through the original Bun container. No image rebuild required.
set +x
set -euo pipefail
if [[ $# != 1 && $# != 2 ]]; then
  echo "Usage: bash scripts/reset-password.sh EMAIL [ORIGINAL_CONTAINER]" >&2
  exit 2
fi
container=${2:-hamster}
email=$1
[[ $container != -* && -n $container && $email == *@* ]] || exit 2

run_account() {
  docker exec -i --user hamster --workdir /app --env "RESET_EMAIL=$email" --env "RESET_MODE=$1" "$container" bun -e '
    import pg from "pg"
    import { Scrypt } from "@adonisjs/hash/drivers/scrypt"
    const e = process.env
    const db = new pg.Client({
      host: e.DB_HOST, port: Number(e.DB_PORT || 5432), database: e.DB_DATABASE,
      user: e.DB_USER, password: e.DB_PASSWORD, connectionTimeoutMillis: 10000,
    })
    let problem = "Could not connect to the original Hamster database."
    try {
      await db.connect()
      problem = "Account lookup failed."
      const {rows} = await db.query("SELECT id FROM users WHERE email = $1", [e.RESET_EMAIL])
      if (rows.length !== 1) {
        problem = "Expected one account. Check the email spelling and capitalization."
        throw Error()
      }
      if (e.RESET_MODE === "check") {
        console.log(rows[0].id)
      } else {
        problem = "Use a password of at least 12 characters and at most 1024 bytes."
        const password = await Bun.stdin.text()
        if (Array.from(password).length < 12 || Buffer.byteLength(password) > 1024) throw Error()
        problem = "Could not create the password hash."
        const hash = new Scrypt({cost:16384, blockSize:8, parallelization:1, maxMemory:33554432})
        const phc = await hash.make(password)
        if (!await hash.verify(phc, password)) throw Error()
        problem = "Password update failed. Check the account and database permissions."
        await db.query("BEGIN")
        const result = await db.query(
          "UPDATE users SET password=$1, updated_at=now() WHERE email=$2 AND id=$3 RETURNING password",
          [phc, e.RESET_EMAIL, e.RESET_MODE]
        )
        if (result.rowCount !== 1 || result.rows[0].password !== phc) throw Error()
        await db.query("COMMIT")
        console.log("Password updated. Sign in again with your new password.")
      }
    } catch {
      console.error(problem)
      process.exitCode = 1
    } finally {
      await db.end()
    }
  '
}

account=$(run_account check </dev/null)
[[ $account =~ ^[a-fA-F0-9-]{36}$ ]] || { echo "Unexpected account ID. No changes made." >&2; exit 1; }
printf 'Reset password for %s in %s\n' "$email" "$container"
unset first second
trap 'unset first second' EXIT
IFS= read -r -s -p 'New password (12+ characters): ' first </dev/tty
printf '\n'
IFS= read -r -s -p 'Confirm new password: ' second </dev/tty
printf '\n'
[[ -n $first && $first == "$second" ]] || { echo "Passwords empty or different. No changes made." >&2; exit 1; }
printf '%s' "$first" | run_account "$account"
