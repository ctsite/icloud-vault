# Security policy

Vault for iCloud holds a family's photos and the sign-ins to their Apple
IDs, so security reports are welcome and taken seriously.

## Reporting a vulnerability

Please report vulnerabilities privately, through GitHub's **private
vulnerability reporting**: on the repository's **Security** tab, choose
**Report a vulnerability**. Do not open a public issue for them.

Say which version is affected (**About and updates** on the website, or
`icloud-vault --version`), how it is installed, and how to reproduce the
problem. Leave out real Apple IDs, passwords, tokens and photos; made-up
ones are enough.

You will get an answer as soon as possible. A fix is released first, then
the report is published as a GitHub security advisory, crediting you unless
you prefer otherwise.

## Supported versions

Fixes go into the newest release. Before 1.0, only the latest minor
version gets them; upgrading is the way to get a fix.

## Scope

In scope: the service, its website and API, the container image as
published, and the upgrade path. Problems in Apple's services, or in the
Alpine packages of the image (report those to Alpine), are not, though
telling us helps us ship a fixed image sooner.

See [docs/security.md](docs/security.md) for how the service protects what
it stores, and what is left to the people who run it.
