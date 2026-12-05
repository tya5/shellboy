# Protocol next (#589)

Removed `artifact.read` and its CLI binding without a compatibility route.
Artifact registration, version history, list filters, and removal are unchanged.
Consumers need independent access to content. Registration neither serves files
nor binds the artifact to a service. Core does not relay artifact bytes.
