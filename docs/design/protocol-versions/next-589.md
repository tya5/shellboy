# Protocol next (#589)

Removed `artifact.read` and its CLI binding without a compatibility route.
Artifact registration, version history, list filters, and removal are unchanged.
Consumers access app files through the producing service and local files from a
client on the owner machine. Core does not relay artifact bytes.
