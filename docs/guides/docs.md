# Find a guide

[Guide index](README.md) · [Agent Guide](agent-guide.md) · [CLI reference](cli-reference.md)

`shellboy docs` reads guides bundled into the executable and from folders registered in `config.toml`. Browsing needs no repository, running Shellboy owner, or API connection.

## Browse the hierarchy

```sh
shellboy docs list
shellboy docs list --parent shellboy
shellboy docs list --parent shellboy/work
shellboy docs get --id shellboy/agent-guide
shellboy docs get --id shellboy/delegation
```

The list's `id` and `parent_id` are logical IDs independent of file placement. `shellboy/start` contains introductory guides, `shellboy/work` contains task guides, and `shellboy/reference` contains references. Listing returns direct children; search's `--parent` includes descendants.

## Register a folder

```sh
shellboy docs source add --name team --path ./handbook
shellboy docs source list
shellboy docs source get --name team
shellboy docs source update --name team --path ./new-handbook
shellboy docs source remove --name team
```

If configuration is broken, `docs list --source shellboy` and bundled guide IDs still work.

Registrations are global to one owner and store a name and an absolute path. A folder is a menu category, and every `.md` file is a guide. The first heading supplies the title (the filename is the fallback); the first paragraph supplies the summary. There is no frontmatter or special filename. `shellboy` is reserved for the bundled guides. Adding the same name and path is a no-op; use `update` to move it. An unavailable folder remains visible as an unavailable branch. Remove only unregisters the folder; it does not delete files or change a RAG index.

### Edit the running owner's registry over IPC

The CLI and IPC both use the running owner's registry for the selected `--data-dir`. `docs.source.list` returns `items`; `docs.source.get` takes a `name`. Add and update take a name and absolute path over IPC; remove takes a name and optionally `expected_path`. Mutations have operation receipts. If the write reply is lost, look up its receipt on the same owner before issuing another edit.

To unregister only the path you observed, run
`shellboy docs source remove --name team --expected-path /absolute/saved/path`.
Pass the exact `source.path` returned by `docs source get`; Core compares the
stored string in the same transaction as the removal, without resolving the
expected path. See the [saved removal transaction](https://github.com/tya5/shellboy/blob/65d6489244d0d6fe6733005e94db74dfca98a820/src/docs/registry.rs#L233-L254). On a mismatch the result is `state: "changed"`, `removed: false`,
and `written: false`; `source` describes the registration that was kept. Without
an expected path, remove still unregisters by name alone.

The registry limit is 1 MiB in total, measured as UTF-8 name and path bytes plus four bytes per registration. An over-budget add or update is refused without changing the registry. Unfiltered and multi-source lookups use one snapshot in registry order. A single custom source is read by name.

With no owner running, browse and search show bundled guides only and flag custom sources as unavailable. An explicit custom source request names the unavailable source; there is no fallback to the configuration file.

On startup after upgrading, each owner checks its selected file's old `[[docs.sources]]`. If the move succeeds, it copies the eligible registrations into its own database. It never edits the file. `status` and `config get` identify the old key while it is present. Remove it by hand only after the move succeeds. See [Docs source registrations](configuration.md#docs-source-registrations) for how to resolve a name/path conflict and retry. Later changes to the key, or a legacy key in a different selected file, are not applied. Use `docs source` to make changes instead.

## Search by keyword

```sh
shellboy docs search --query 'child agent'
shellboy docs search --query 'background' --parent shellboy/work
shellboy docs search --source shellboy --source team --query 'recovery'
```

The bundled catalogue is English. Search finds sections containing every query word, case-insensitively and in any order; put double quotes around a literal phrase (up to 16 words or phrases total). Search uses top-level ATX headings (such as `## Heading`) as boundaries and links to the enclosing section when `docs get` can open it, or to the document otherwise. Japanese literals present in quoted UI captions can also match without word spacing. Repeat `--source` to select multiple branches with list, search or get; it intersects `--parent` or the requested ID. Search scans bundled guides first, then registered folders in the owner's registry order (persisted sources first, then launch sources in flag order) and files in path order. Scores describe individual hits, not a globally ranked list. A page may be empty and still have a cursor. List examines up to 200 candidates per page. Search returns at most 100 hits per page (`--limit` can ask for fewer). Separately, one search call takes up to 1,024 steps through registered folders and sources and attempts up to 512 file text reads. If either work limit stops the search, the response tells you to pass `next_cursor` as `--cursor` with the same search, even if the page already has hits. Each directory name read is sorted and capped at the same 100,000-entry limit as the registered-folder walk. Pages can reread those names; only examined candidates are classified or opened. A directory over the cap reports a branch-local `too_wide` fact without blocking other branches. A search excerpt is not the full document. Use its `owner_read` command with `docs get` to read the source. Explicitly select `rag search` for semantic search or searches spanning guides and other documents.

## Semantic indexing

```sh
shellboy docs index --source shellboy --dry-run
shellboy docs index --source shellboy
shellboy rag search --scope source:shellboy --mode semantic --query 'recover work'
```

Use `--all` instead of `--source` to select all sources. Dry-run previews bounded Markdown file and byte counts from docs, not expected RAG changes, and writes nothing. Live indexing explicitly hands the whole registered folder to RAG, which applies its own format and exclude rules. Bundled guides are exported into the stable `DATA_DIR/docs-export/shellboy/` root. Semantic indexing may incur embedding charges. Browse and search never start indexing.

## Versions and pagination

list/search return `items` and `next_cursor`; get returns Markdown `text`, `sections`, `links`, and `next_cursor`. To continue, pass `--cursor` with the same ID and section, or the same search conditions. You may change the page size for the next request.

`version` identifies the combined catalogue configuration and bundled guide version. Individual folder and file revisions are checked separately when continuing a read. Bundled documents include a SHA-256 `content_hash`. get's `start` / `end` are UTF-8 byte positions relative to the whole document; pages never split a character. Use a `sections` ID with `--section`. Reusing a cursor after an update or with different conditions is an error; start a new request.

`links` distinguish `bundled` guide links, `external` web links, and `repository` links available only in the development repository. The latter two are not bundled text. A link to development material does not imply that its file exists in your working environment.

These commands do not operate on an owner or persist operation receipts. They ignore `--operation-id`. Conversation commands still require an owner running against the same data-dir.
