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

Registrations are `[[docs.sources]]` entries with a name and an absolute path. A folder is a menu category, and every `.md` file is a guide. The first heading supplies the title (the filename is the fallback); the first paragraph supplies the summary. There is no frontmatter or special filename. `shellboy` is reserved for the bundled guides. Adding the same name and path is a no-op; use `update` to move it. An unavailable folder remains visible as an unavailable branch. Remove only unregisters the folder; it does not delete files or change a RAG index.

### Edit the running owner's registry over IPC

The `docs source` CLI above works without an owner and edits the local config it
selects. An IPC client can instead use a running owner advertising
`docs.source.registry`. These calls use the config the owner selected at startup,
including `--config FILE`; they accept no config-path override and refuse if
there is no selected config file.

1. Call `docs.source.list` on that owner; keep its `items` and `content_hash`.
2. Call `docs.source.add` with `name`, an absolute `path`, and `expected_hash`
   from list, or `docs.source.remove` with `name` and `expected_hash`. These
   are receipt-backed owner writes. There is no IPC `update` operation.
3. On `operation_conflict` with `reason: expected_hash_changed` and
   `request_may_have_been_applied: false`, list again and review the change before
   submitting a new edit. If the write reply is lost, look up its receipt on the
   same owner instead of issuing a second edit under a fresh ID.

## Search by keyword

```sh
shellboy docs search --query 'child agent'
shellboy docs search --query 'background' --parent shellboy/work
shellboy docs search --source shellboy --source team --query 'recovery'
```

The bundled catalogue is English. Search finds sections containing every query word, case-insensitively and in any order; put double quotes around a literal phrase (up to 16 words or phrases total). Search uses top-level ATX headings (such as `## Heading`) as boundaries and links to the enclosing section when `docs get` can open it, or to the document otherwise. Japanese literals present in quoted UI captions can also match without word spacing. Repeat `--source` to select multiple branches with list, search or get; it intersects `--parent` or the requested ID. Search scans bundled guides first, then registered folders in config order and files in path order. Scores describe individual hits, not a globally ranked list. A page may be empty and still have a cursor. List examines up to 200 candidates per page; search processes up to 100 work units, including skipped candidates and file text chunks. Each directory name read is sorted and capped at the same 100,000-entry limit as the registered-folder walk. Pages can reread those names; only examined candidates are classified or opened. A directory over the cap reports a branch-local `too_wide` fact without blocking other branches. A search excerpt is not the full document. Use its `owner_read` command with `docs get` to read the source. Explicitly select `rag search` for semantic search or searches spanning guides and other documents.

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
