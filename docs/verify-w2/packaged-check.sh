#!/usr/bin/env bash
# Output: docs/verify-w2/packaged-check.txt (run: bash docs/verify-w2/packaged-check.sh > docs/verify-w2/packaged-check.txt).
# Needs builds/ronin-atlas/atlas-0.1.1-windows-x64.zip unzipped into target/verify-w2/unzip first:
#   unzip -q -o ../../builds/ronin-atlas/atlas-0.1.1-windows-x64.zip -d target/verify-w2/unzip
# Stop the server afterwards by the PID in target/verify-w2/scratch/serve.pid (or taskkill by its Windows PID).
# Verifier: the packaged atlas.exe, extracted from builds/ronin-atlas/atlas-0.1.1-windows-x64.zip, run from a scratch
# folder: index, query, a foreign database, a bad --exclude, then serve on 127.0.0.1:47120 with API checks.
set -u
source "${RONIN_ROOT:?set RONIN_ROOT to the RONIN Labs workspace}/tools/env.sh"
cd "$(dirname "$0")/../.." || exit 1
U="$PWD/target/verify-w2/unzip"; S="$PWD/target/verify-w2/scratch"
rm -rf "$S"; mkdir -p "$S"
cp -r tests/fixtures/ts-app "$S/repo"; cp -r tests/fixtures/ts-app "$S/repo2"
cd "$U" || exit 1
run() { echo; echo "\$ $1"; eval "$1" 2>&1; echo "(exit status $?)"; }
run './atlas.exe --version'
run './atlas.exe index ../scratch/repo --no-git'
run 'ls -A ../scratch/repo/.atlas'
run './atlas.exe query --repo ../scratch/repo stats --compact | head -c 300; echo'
run 'ls -A ../scratch/repo/.atlas'
# another program's SQLite file given as --db
py -c "import sqlite3,sys; c=sqlite3.connect(sys.argv[1]); c.execute('create table notes(id integer primary key, body text)'); c.execute(\"insert into notes(body) values ('keep me')\"); c.commit(); c.close()" "$(cygpath -w "$S/app.db")"
run 'sha256sum ../scratch/app.db'
run './atlas.exe index ../scratch/repo --db ../scratch/app.db --no-git'
run 'sha256sum ../scratch/app.db; ls -A ../scratch | grep app.db'
# a bad exclude pattern
run "./atlas.exe index ../scratch/repo2 --exclude 'a[' --no-git"
run 'ls -A ../scratch/repo2 | grep -c "^.atlas$"'
run "./atlas.exe index ../scratch/repo2 --db ../scratch/bad.db --exclude 'a[' --no-git"
run 'ls -A ../scratch | grep -c "^bad.db"'
# serve
./atlas.exe serve ../scratch/repo --port 47120 > "$S/serve.log" 2>&1 &
echo $! > "$S/serve.pid"
for i in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:47120/api/health" && break; sleep 0.2; done
c() { echo; echo "\$ curl $*"; curl -s -w '\n[HTTP %{http_code}, %{content_type}]\n' "$@" | head -c 400; echo; }
c "http://127.0.0.1:47120/api/health"
c "http://127.0.0.1:47120/api/search?q=%00"
c "http://127.0.0.1:47120/api/search?q=button"
c -H "Host: attacker.example:47120" "http://127.0.0.1:47120/api/health"
c -H "Host: 127.0.0.1.nip.io:47120" "http://127.0.0.1:47120/api/health"
c -H "Host: 192.168.1.20:47120" "http://127.0.0.1:47120/api/health"
c -H "Host: 127.0.0.2:47120" "http://127.0.0.1:47120/api/health"
c "http://127.0.0.1:47120/api/hotspots?limit=abc"
c "http://127.0.0.1:47120/api/file/999999"
c -X POST "http://127.0.0.1:47120/api/health"
c -I "http://127.0.0.1:47120/"
netstat -ano | grep ":47120 " | grep LISTENING
