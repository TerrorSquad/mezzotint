#!/bin/sh
# Signs the plugin directory's index (ADR 0025, decision 5) with the owner's ed25519 key, using OpenSSL 3 or later.
#
# The private key stays offline: make it on a machine (or an encrypted drive) that never holds a checkout pushed
# anywhere, keep it there, and never commit it, paste it into CI or put it in this repository. Only the public key
# goes into the binary (`directory::PUBLIC_KEY` in crates/mezzotint-core/src/directory.rs), and only the signature
# (`index.json.sig`) goes into the directory repository beside `index.json`.
#
#   tools/directory-sign.sh keygen <key.pem>            make the key (once), print its public half for PUBLIC_KEY
#   tools/directory-sign.sh pubkey <key.pem>            print the public half again
#   tools/directory-sign.sh sign <key.pem> <index.json> write <index.json>.sig (64 raw bytes) and check it
#
# Sign the exact bytes you publish: any change to index.json after signing (a reformat, a line ending) makes every
# Mezzotint say "The directory's list didn't check out".
set -eu

die() {
	echo "$*" >&2
	exit 1
}

pubkey() {
	# the DER public key ends with the 32 raw key bytes; print them as the Rust array PUBLIC_KEY takes
	openssl pkey -in "$1" -pubout -outform DER | tail -c 32 | od -An -v -tu1 |
		awk '{ for (i = 1; i <= NF; i++) a[n++] = $i } END { s = "["; for (i = 0; i < n; i++) s = s (i ? ", " : "") a[i]; print s "]" }'
}

[ $# -ge 2 ] || die "usage: $0 keygen|pubkey <key.pem> | sign <key.pem> <index.json>"
case "$1" in
keygen)
	[ ! -e "$2" ] || die "$2 exists; not overwriting a key"
	(umask 077 && openssl genpkey -algorithm ed25519 -out "$2")
	echo "Private key written to $2 (mode 0600). Keep it offline. PUBLIC_KEY:"
	pubkey "$2"
	;;
pubkey)
	pubkey "$2"
	;;
sign)
	[ $# -eq 3 ] || die "usage: $0 sign <key.pem> <index.json>"
	openssl pkeyutl -sign -rawin -inkey "$2" -in "$3" -out "$3.sig"
	[ "$(wc -c <"$3.sig" | tr -d ' ')" = 64 ] || die "the signature isn't 64 bytes"
	pub=$(mktemp)
	trap 'rm -f "$pub"' EXIT
	openssl pkey -in "$2" -pubout -out "$pub"
	openssl pkeyutl -verify -pubin -inkey "$pub" -rawin -in "$3" -sigfile "$3.sig" >/dev/null ||
		die "the signature didn't verify"
	echo "Signed: $3.sig"
	;;
*)
	die "unknown command $1"
	;;
esac
