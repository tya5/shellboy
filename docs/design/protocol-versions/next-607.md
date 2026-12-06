## Protocol next: selected conversation observation (#607)

`conversation.observe` reads the exact Thread's selected History window and
current live reply in one owner observation. The owner's live reply ID is
reserved at attempt admission and is also the ID of the node if adopted.
A client may supply the one live reply it has already displayed so Core can
report `live`, `saved`, `not_kept`, or `unavailable` for that exact ID.

The call reads at most 50 selected row headers and returns at most one bounded
live text window. Live and painted window coordinates count Unicode scalars in
public reply text. `saved.window_matches` verifies the painted range's SHA-256
against the selected canonical source. A mismatch does not change adoption;
the final response remains authoritative. A stale instance cannot provide
negative disposition evidence. End notifications are hints, not prerequisites
for observing the saved result.
