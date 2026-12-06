# Contributing to Taskel

Thanks for helping. Read `docs/SPEC.md` first: it is the source of truth for architecture and conventions.

## License of contributions

Taskel is released under the **GNU AGPL-3.0-only** (see `LICENSE`). A commercial license is also offered to
organisations that cannot comply with the AGPL. To make that possible, every contribution needs a sign-off:

1. Sign every commit with the Developer Certificate of Origin: `git commit -s` (adds `Signed-off-by: Name <email>`).
2. By opening a pull request you also grant the maintainer a perpetual, worldwide, non-exclusive, royalty-free right to
   use, modify and **sublicense your contribution under any license**, including the commercial one. You keep your
   copyright. If you cannot agree to this, open an issue first so we can talk about it.

Do not contribute code you do not have the right to license, or code under a license that is incompatible with the AGPL.

## Workflow

- Open an issue before large changes.
- `scripts/gate.sh` must pass for the parts you touch. Do not weaken a check to make it pass.
- Code, comments, docs and commit messages are in English; UI strings go through i18n (`es` and `en`).
- One logical change per commit, subject `area: summary`.

## Support the project

Donations and sponsorships are welcome: see the Sponsor button of the repository (`.github/FUNDING.yml`). Questions about
the commercial license go to [GitHub Discussions](https://github.com/DeylerAF/taskel/discussions).
