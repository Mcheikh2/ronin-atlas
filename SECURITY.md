# Security

## Reporting a vulnerability

Please report security problems through the project's issue tracker. If the details should not be
public, open an issue that asks a maintainer to contact you, without the details, and they will
arrange a private channel. There is no bug bounty.

## What Ronin Atlas does and does not do

Atlas reads a repository on your machine and writes one index file. It does not execute the code it
reads, does not install anything, and makes no network requests of its own. The only other program it
starts is `git` (with `GIT_TERMINAL_PROMPT=0`), with fixed arguments, to read history: `git rev-parse`,
`git merge-base --is-ancestor` and `git log --numstat`.

| Boundary | How it is enforced |
|---|---|
| Files read | Only below the repository given to `atlas index`. Discovery honours `.gitignore`, skips hidden folders and dependency/build folders, and skips files larger than `--max-file-kb` (1,024 KiB by default). |
| Files written | Only the index: `<repo>/.atlas/atlas.db` by default, or the path given with `--db` (plus SQLite's `-wal`/`-shm` files next to it). When the index sits in a folder named `.atlas` (the default), Atlas also writes `.atlas/.gitignore` (`*`) there unless one exists, so the index is not committed by accident. |
| Other databases | `atlas index --db` refuses an SQLite file that Atlas did not write (its `application_id` is not Atlas's and it has no Atlas `meta` row) and leaves it byte for byte untouched, so a mistyped `--db` cannot drop another program's tables. Indexes written before this check existed are recognised by their `meta` row. |
| Code execution | None. Files are parsed with tree-sitter; nothing is imported, evaluated or built. |
| Network listener | `atlas serve` binds to `127.0.0.1` by default. `--host` can bind elsewhere and the help text warns that this exposes your code's structure. |
| DNS rebinding | Every request whose `Host` header is a name other than `localhost` is refused with 403, and so is a request without a `Host` header. IP addresses (`127.0.0.1`, `[::1]`, `192.168.1.20`, ...) are accepted: a rebinding attack needs a host name that the attacker's DNS points at your machine, and accepting addresses is what lets `--host 127.0.0.2` work, or `--host 0.0.0.0` answer at the machine's LAN address. |
| Writes over HTTP | None. Only GET and HEAD are answered (others get 405), and the server opens the index read-only (`SQLITE_OPEN_READ_ONLY`). |
| Cross-origin reads | No CORS headers are sent, so other web pages in your browser cannot read the API's responses. |
| Static files | Served only from the UI bundle embedded in the binary (or the folder given with `--ui-dir`). Paths containing `..`, backslashes, drive letters or root components are refused. |
| Headers | `Content-Security-Policy: default-src 'self'; script-src 'self'; ... object-src 'none'; frame-ancestors 'none'`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`, `X-Frame-Options: DENY`. The UI loads no external script, font or image. |
| Input | Every query parameter is checked: numbers must parse, `limit` is clamped to 1 to 10,000, search text is limited to 200 characters, an unknown bucket or file gives a JSON error (400/404), never a crash. A query string that does not parse (`limit=abc`) gets the same JSON `{"error": ...}` body. |

These boundaries are tested: `crates/atlas-cli/tests/e2e.rs` (`serve_and_query_the_api`) sends
requests with a foreign `Host`, without one, with POST and DELETE, with path traversal and with bad
parameters, and checks the status codes and headers; unit tests in `crates/atlas-server` cover path
cleaning, host names and which hosts are served, and `store::tests::leaves_other_programs_databases_alone`
in `crates/atlas-core` covers the refusal of a foreign database.

## Threat model

**In scope.** A malicious *repository* (for example one you cloned to review): files crafted to crash
the parser, enormous files, deep folder trees, odd file names, a `tsconfig.json` that `extends` a path
outside the repository. Atlas parses untrusted text and must not execute it, follow it outside the
repository, or fall over on it. tree-sitter parsers are error-tolerant; oversized files are skipped;
`extends` is only followed for relative paths inside the repository.

**In scope.** A malicious *web page* in your browser while `atlas serve` runs: it cannot read the API
(no CORS), cannot reach it through a rebinding domain (Host check), cannot change anything (read-only,
GET only) and cannot frame the UI (`frame-ancestors 'none'`).

**Out of scope.** Other users or programs on the same machine: anything that can read your files can
read the index too, and anything that can connect to 127.0.0.1 can query the API. Anyone you expose
the server to with `--host`: they can read everything the index holds about your code (paths, symbol
names, commit messages, author names and e-mail addresses).

**What the index contains.** File paths, symbol names and spans, import specifiers, complexity, and
from git: commit hashes, dates, subjects, author names and e-mail addresses. It does not contain file
contents. Treat it like the repository's metadata: do not publish it for a private repository.

## Known gaps

- No fuzzing of the extractors has been done.
- `git` is found on `PATH`; a hostile `git` executable on your `PATH` is outside what Atlas can defend
  against.
- `git` reads the repository's own `.git/config`. A clone does not copy that file, but a repository
  folder received whole (an archive that includes `.git`) brings its own configuration, and some `git`
  options name programs to run. Treat such a folder as you would before running any `git` command in
  it, or index it with `--no-git`.
- The server has no authentication; it relies on binding to loopback.
