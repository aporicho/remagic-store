# First-party catalog

This directory is the signed v1 first-party catalog. Artifact URLs, exact byte
sizes and SHA-256 values must match immutable GitHub Release assets before the
catalog is published.

`trusted-keys.json` contains only the public half of the current release key.
The private half stays outside every repository. Key rotation first ships a
new public key through a reviewed Store update, then publishes a catalog signed
by that key. Catalogs use a bounded expiration window and monotonic revision.
