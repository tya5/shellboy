# Attaching files and images

[User Guide](user-guide.md) · [TUI controls](tui.md) · [Guide index](README.md)

Ordinary attachments are references to resolved absolute paths, not file copies. Send preparation checks the path's current contents; it sends bytes only for a live or newly attached slot. Saving a conversation does not save or restore earlier versions of external files.

## Adding a file to a draft

Type these commands manually in the TUI and press Enter:

```text
/attach /path/to/report.pdf
/attach "/path/with spaces/notes.md"
/attachments
```

Relative paths resolve against the current Thread's cwd. Inspect draft IDs, kinds, and paths using `/attachments`, then enter and send the ordinary request text. The first send saves the Thread, request, and attachment references together.

Currently `/attach` uses kind `file`. To send an external path as an image, use the CLI's `--kind image` below; for clipboard images, use `/image`. Do not assume the TUI automatically changes input to image based only on the extension.

## Adding to a saved Thread through the CLI

These are Bash/zsh examples. Replace `THREAD_ID` with the actual Thread ID. Humans in external terminals must specify `--thread`; if using a different data directory from the TUI, add the same `--data-dir /path/to/shellboy-data` to each command. Inside a model shell, the current Thread can be omitted.

```sh
shellboy attachment add --thread THREAD_ID --path /path/to/chart.png --kind image
shellboy attach --thread THREAD_ID /path/to/report.pdf --kind file
shellboy attachment list --thread THREAD_ID --limit 50
shellboy attachment list --thread THREAD_ID --limit 50 --cursor NEXT_CURSOR
```

`attachment.add` returns its added attachment records in `result`; retrieve an ID from, for example, `result[0].attachment_id`. `attachment.list` returns a bounded page object in `result`: `items` holds this page and `next_cursor` is present when more rows remain. Pass that cursor to the next list request with the same Thread. The default page size is 50 and the maximum is 200. Each add/list item includes `attachment_id`, `source_node_id`, `delivery_status`, `path`, `kind`, `selected`, `managed`, and, when applicable, `unavailable_reason`. `delivery_status` is `accepted` (request accepted), `held` (pending application), `applied` (adopted into the path), or `cancelled`. Even applied does not mean the model has read the file.

On Windows, a managed attachment result may also include `display_path`, a
label without the verbatim drive prefix. Display it if present; otherwise
use `path`. For opening, saving a draft or reattaching, always pass the
original `path` unchanged, not the label.

`attach PATH --kind KIND` aliases `attachment add --path PATH --kind KIND`. Kind is required: use `image` or `file`. CLI relative paths resolve against the CLI invocation's cwd; a separate human terminal may have a different cwd from the Thread.

Repeat `--path` to register several files of the same kind as one batch. Core
checks every path under the existing attachment rules before registering any of
them. An explicit `attachment add` refuses a file already over
`limits.attachment_file_bytes` with `input_limit` (`actual_bytes` and
`limit_bytes` in the error details). It does not add any references from that batch. Send-time
preparation still handles oversized draft attachments and files that grew after
registration as unavailable.

A CLI addition belongs to a dedicated node that records its source. Additions from a model shell are applied after all results of that tool group; they do not interrupt the current request or attach themselves to the latest human message. They remain held during stopping/recovery wait, and apply after explicit retry of the same Run. Pending additions from a stopped old Run are not silently moved to a new Run; attach again if needed. Preparation occurs for the next model request. Acceptance JSON alone does not prove the model could read the contents; inspect sending and response results too. Adding the same path twice creates separate elements and counts twice toward the request's total capacity.

Earlier images are not reattached to a subsequent message that has no attachments. Earlier attachments are resent at their positions in the original messages; history resends differ from newly adding an attachment now. Repeating the same operation ID does not create extra attachments or source nodes.

When a Thread uses the Anthropic Messages dialect, PDF and UTF-8 text file
attachments are sent as documents. For an otherwise readable file that cannot
be sent as a Messages document, the request contains a short notice instead of
the file. This also applies to attachments replayed after switching models;
you do not need to attach them again.

## Changes, missing files, and explicit reload

Later requests can observe changes, but do not send the changed contents in the old slot. Attach the path again to send the new version. Normally attributes such as size and modification time determine whether RAM conversion cache entries can be reused. There is no complete snapshot guarantee against rewrites preserving attributes or changes during reading.

If you suspect a rewrite that preserved attributes, use this command on a saved Thread:

```text
/reload-attachments
```

Alternatively press lowercase `r` in the `/attachments` management screen. Explicit reload bypasses the cache, checks current contents and hashes, and displays results. It does not by itself send a new conversation request or resume recovery wait.

An attachment's original slot is fixed by its first adopted send, per Thread and attachment ID. Unchanged files keep the same bytes at that slot. If a later adopted send observes a change or the file is unavailable (including unreadable or over its individual limit), a fixed omission replaces the bytes permanently. If the file was unavailable at first adoption, the omission has no sent fingerprint. Failed attempts do not fix or retire a slot. The omission records the attachment ID, path, kind and original sent fingerprint if any; Shellboy holds no copy of those old bytes. Later observations may add a small metadata-only notice, never the newer file bytes. Once adopted, the notice replays as a past event. To read current text, use the shell; to submit a file or image again, run `shellboy attach PATH --kind file` or `shellboy attach PATH --kind image`. This creates a new attachment ID at the tail, even if the file reappeared or reverted.

For an existing saved Thread, use `shellboy attachment reload --thread THREAD_ID`
to run the same explicit check from the CLI. Inspect its result before sending;
reload does not submit a message or replace the bytes of a previously sent slot.

## Excluding an attachment from sending

```text
/attachments
/detach ATTACHMENT_ID
```

CLI equivalents:

```sh
shellboy attachment remove --thread THREAD_ID --attachment ATTACHMENT_ID
shellboy attachment list --thread THREAD_ID
```

Use IDs to distinguish removal from a draft from exclusion from a saved Thread's send selection. Neither deletes the external file. Original conversation nodes and references remain. Inspect `selected`, `managed`, and `unavailable_reason` for actual send selection and unavailability reasons.

Excluded attachments do not automatically return when capacity becomes available. Reattach by path if needed. A fork inherits send selection at that time; it does not unconditionally share later changes in the original Thread. Attachments in a compacted/replaced interval are also excluded from sending and must be reattached if needed.

## Clipboard images

Copy an image to the OS clipboard, then run `/image` or its alias `/paste-image` in the TUI. This differs from ordinary text paste. A background worker retrieves the image and produces PNG, then adds the prepared image to the original draft. If you switch or edit drafts during this operation, a late result does not silently enter a different draft.

Managed clipboard images have the same absolute `path` in add/list results and
request metadata as ordinary attachments. They remain writable; later sends use
the same current-content hash comparisons and change records. List observations
include `unavailable_reason` when a path is missing or reclaimed. These facts do
not keep a file available or replace the next send's read.

Shellboy stores clipboard captures as managed PNGs. The native draft attachment transfer (`draft.image`) accepts PNG, JPEG, GIF, and WebP for image uploads, detected by their bytes. For other files, send `kind: file` and the original filename (a single name, not a path). Core stores the original bytes without conversion, preserves the filename for delivery, and applies the ordinary file attachment rules when sending. An upload can succeed even if its content cannot be sent. See the [protocol reference](../design/protocol.md#native-draft-attachment-transfer-311-573) for the exact transfer limits. The managed store does not copy ordinary external attachments. References from drafts, selected Threads, forks, and in-flight sends protect managed files from reclamation. Sending holds a pin; eviction from cache does not release the content until actual use ends.

Managed files removed from selection or drafts become candidates for age/capacity reclamation. Even after reclamation, history retains references and the reason for unavailability, but content cannot be restored. Shellboy does not unlink external files during this reclamation. Clipboard availability depends on OS and desktop/remote environment.

## Capacity and format limits

| Setting | Default | What it counts |
| --- | --- | --- |
| `limits.attachment_file_bytes` | 20MiB | Original bytes of one element |
| `limits.attachment_request_bytes` | 40MiB | Total original attachment bytes per request; duplicate references count separately |
| `cache.attachment_base64_bytes` | 64MiB ([Configuration](configuration.md)) | RAM cache of bytes and conversions, separate from API input limits |

1MiB is 1,048,576 bytes. Base64 and JSON are larger than the original. Raising Shellboy limits does not increase proxy/model request-size or image-count limits.

When the total exceeds the limit, attachments already sent as history are excluded oldest first. Newly added attachments remain protected until a successful request completes; Shellboy does not guess their importance and discard them. Adding protected content that alone exceeds the limit is an error. If files grow after acceptance and protected content exceeds the limit, the request is held in recovery wait too. Reduce, shrink, or split the target content, then explicitly retry.

Shellboy identifies PNG, JPEG, GIF, WebP and PDF from their signatures and
valid UTF-8 text from its bytes rather than its extension. A file that is
neither recognized nor readable text is treated like an unavailable attachment:
the original position carries no file bytes. The model receives an English
status notice at the conversation tail. After successful adoption, later
requests replay the notice as historical context. The original file and reference remain; the notice does not establish a
successful file-send baseline. The TUI shows an unavailable-attachment warning
for the latest observed attempt, using the configured UI language. Use
`/reload-attachments` to inspect current contents; this rereads the file and is
not proof of its bytes in the earlier request. After conversion, attach the file
again to send it under a new ID. The saved attempt manifest records the unavailable
state instead of a successful file send.

Accepting paths with arbitrary extensions does not mean the model understands their content. Image, PDF, and other file support depend on the proxy/model. Shellboy does not automatically add Office conversion, OCR, or audio/video conversion. For rejection of an unsupported format, convert it yourself into a supported input, exclude the attachment, or choose a suitable connection. There is no automatic model or format fallback.

See [Recovery and storage](recovery-and-storage.md) for retention, reclamation, and quotas, and [History and search](history-and-search.md) for original-content references.
