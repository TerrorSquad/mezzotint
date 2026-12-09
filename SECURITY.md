# Security policy

Mezzotint keeps private libraries, so a weakness in it matters. Thank you for taking the time to report one.

## Reporting a weakness

Report it privately, never in a public issue, a discussion or a pull request:

- through GitHub's private vulnerability reporting (the **Report a vulnerability** button on the repository's
  **Security** tab), or
- by email to goran@goranninkovic.com.

Say what you found, how to reproduce it, and which version (Settings › About's **Copy details** carries it and no
paths). Leave out your library, your key, addresses and anything else private: a report never needs them.

There is no PGP key for now. GitHub's private reporting is encrypted in transit and seen only by the maintainer.

## What happens next

- An acknowledgement within 7 days. That is a goal, not a promise: Mezzotint has one maintainer.
- A fix, then disclosure once a release carries it. You are credited if you want to be.
- There is no bug bounty.

## Supported versions

Only the latest release gets security fixes.

## Scope

In scope:

- the app and the `mezzotint-cli` command-line tool;
- the library format and its encryption (ADR 0010, ADR 0016);
- the plugin sandbox (ADR 0023, ADR 0025);
- the download engine's rules (the private-network guard, robots.txt, what may be requested).

Out of scope:

- a third-party plugin acting within the permissions you granted it;
- the content of the sites you download from;
- an attacker who already holds your unlocked session and your key.

What Mezzotint guards against, and what it doesn't, is set out in the
[threat model](docs/security/threat-model.md).
