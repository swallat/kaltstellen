# Signing updates (UP1)

Every release carries `checksums.txt.minisig`, a [minisign](https://jedisct1.github.io/minisign/)
signature of `checksums.txt`. The updater checks it with the public keys
listed in `src/update/trusted-keys.txt` before it looks at any sum, so a
release published with a stolen GitHub token still cannot be installed
without the private key. Decision: [open-decisions.md](open-decisions.md)
"Update signing"; client behaviour: [spec.md](spec.md) UP1 "Signature".

The private key lives only in the Actions secret `MINISIGN_SECRET_KEY`. It
is never committed, posted or put in a message.

## State

The owner's public key (SLH-DSA, key ID `CE2B5285100EE567`) is listed in
`src/update/trusted-keys.txt`. From the version that contains it, every
release must be signed, so the secret `MINISIGN_SECRET_KEY` has to be set
before the next tag.

## One-time setup (the owner)

1. Create a key pair without a password, on your own machine:

   ```text
   minisign -G -W -p kaltstellen.pub -s kaltstellen.key
   ```

   Either algorithm works: Ed25519 and the post-quantum SLH-DSA (the
   default of newer minisign versions, signature file about 10 KiB). The
   workflow and the client take the algorithm from the key.
2. Store the **content** of `kaltstellen.key` in the repository secret
   `MINISIGN_SECRET_KEY` (Settings, Secrets and variables, Actions, New
   repository secret). Keep a copy of the file in a password manager; losing
   it means a key change (below). Then delete the file from the disk.
3. Put the public key in `src/update/trusted-keys.txt`: the second line of
   `kaltstellen.pub` (it starts with `RW`, or `U0` for SLH-DSA), on a line of
   its own. Open a pull request with it.
4. Tag the next release. The release workflow signs `checksums.txt`, checks
   the signature against the listed keys (a wrong secret fails the release
   before anything is published) and publishes `checksums.txt.minisig`.

**Order matters:** a version that lists a key requires a signature from
every release it installs. So the version with the key must itself be
published *with* a valid signature (it is: step 4), and from then on each
release must be signed. A client older than that version checks nothing and
updates to it as before. Releases without a signature (before the key, or
tagged while the secret is missing) are refused by clients that list a key:
they stay on their version and show `KS809`.

While `trusted-keys.txt` lists no key, updates are checked by SHA-256 only
and the workflow only warns that the release is unsigned. Once a key is
listed, a release without the secret fails instead of being published.

## Dry run

The release workflow on a pull request or by hand signs with a throwaway key
(the secret is only given to a real release) and verifies the result,
without publishing the signature. It shows that the
signing step works before a real tag is pushed.

## Changing the key, or adding another algorithm

`trusted-keys.txt` may list several keys, and a release is accepted when any
of them signed it:

1. Add the new public key as a second line, release (signed with the old
   key, secret still the old one).
2. Replace the secret with the new private key, release (signed with the
   new key; clients with both lines accept it).
3. After the clients have moved on, remove the old line.

A key that leaked: do the same, but skip step 1 only if you accept that
clients without the new key must be updated by hand.

A second algorithm (for example the post-quantum one) is the same: list its
public key. The format and the check are in `src/update/signature.rs` and
know nothing about the algorithm.
