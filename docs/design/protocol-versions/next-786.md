# Protocol next (#786)

## Automatic conversation retry advice

`thread.get` exposes the saved `automatic_retry.possible_duplicate_charge` and
optional `automatic_retry.reason`. Missing charge evidence is conservative;
possible delivery in any attempt of the same request keeps the warning.
A saved `thinking_binding` reason, or an unrecognized reason, allows a plain
retry label when there is no charge warning; neither means the request was unsent.
