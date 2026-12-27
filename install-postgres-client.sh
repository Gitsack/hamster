#!/bin/sh
# Debian trixie ships PostgreSQL 17. Also install v16 for the original Compose DB.
set -eu
apt-get update
apt-get install -y --no-install-recommends postgresql-client-17 ca-certificates curl gpg
key=/etc/apt/keyrings/pgdg.asc
curl -fsSL https://www.postgresql.org/media/keys/ACCC4CF8.asc -o "$key"
test "$(gpg --show-keys --with-colons "$key" | awk -F: '$1=="fpr"{print $10;exit}')" = B97B0AFCAA1A47F044F244A07FCC7D46ACCC4CF8
echo "deb [signed-by=$key] https://apt.postgresql.org/pub/repos/apt trixie-pgdg main" > /etc/apt/sources.list.d/pgdg.list
apt-get update
apt-get install -y --no-install-recommends postgresql-client-16
rm /etc/apt/sources.list.d/pgdg.list "$key"
