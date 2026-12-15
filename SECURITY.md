# Security policy

JJ is an experimental project with one maintainer. It has had no outside audit. [`THREAT_MODEL.md`](THREAT_MODEL.md) says what it
protects and which risks are known and accepted.

## Report a vulnerability

**Do not open a public issue or pull request.** Report privately through GitHub:

1. Open <https://github.com/jj-chain/jj-core/security/advisories/new>, or use "Report a vulnerability" in the repository's Security tab.
2. Only you, the people you invite and the maintainer see the report.

If you are not sure whether something is a security problem, report it privately.

## What to include

- The commit you looked at, and the operating system.
- What an attacker needs (hash power, a prober key, a place on the network path, ...) and what they gain.
- Steps to reproduce: a test, a script, an input file or a log. A fuzz input or a simulator seed is enough.
- The network rules and node options that matter.
- Whether anyone else knows about it, and whether and how you want to be named.

**Never send real keys, the 24 words, passwords or other people's mail.** Use new test wallets. We will never ask for your words or your
password.

## What happens next

This is a small project with one maintainer. These are aims, not guarantees.

- We aim to acknowledge a report within 14 days. If you hear nothing by then, ask again in the same report.
- We will tell you what we found and what we plan.
- We ask for 90 days before public disclosure, shorter if a fix ships earlier. If a change of consensus rules needs longer, we will say
  so and ask you.
- We publish an advisory for serious problems and name you if you want.
- If someone already uses the weakness against running nodes, say so in the first line. We may then warn operators before there is a fix.
- **There is no bounty yet.**

## Supported versions

No version has been released. Only the newest commit on `main` gets security fixes.

| Version | Security fixes |
|---|---|
| newest commit on `main` | yes |
| older commits, forks | no |

## Scope

**In scope:** everything in this repository: consensus rules, node, wallet, transport, name bridge, sites and gateway, supervisor, prober
and build.

**Elsewhere first:** report a weakness in a dependency or in RandomX to its authors. If it affects JJ, tell us privately too.

**Known and accepted:** the risks listed in `THREAT_MODEL.md`. A way to make one of them clearly worse or cheaper than described is worth a
report.

## Testing

Test on your own machine, on your own network. README.md shows how to start one; give it its own `--network` name. The end-to-end tests
start several local nodes. You do not need anybody else's network.

Do not do any of this to nodes, networks or people that have not agreed to it:

- flood or overload nodes, mailboxes, queues or ports;
- mine, withhold or reorganize blocks to disturb a network;
- sign conflicting finality votes, write false probe results, or use keys that are not yours;
- isolate nodes, or read or change the traffic of others;
- take or bind names that belong to others, or put illegal or harmful content on nodes;
- read, keep or publish other people's data, or use social engineering or physical access.

If you come across other people's data by accident, stop, do not keep it, and report it.
