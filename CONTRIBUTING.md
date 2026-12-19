# Contributing to pad360

Thanks for helping. You do not need to write Rust to contribute: most of what the project needs is **testing on real hardware**.

## Ways to contribute

| You have... | Do this |
|---|---|
| A pad that works | Open a [pad report](https://github.com/victorbueno/pad360/issues/new?template=pad-report.yml) so it is listed as supported. |
| A pad with swapped or missing buttons | Run `pad360 learn`, then open a [mapping issue](https://github.com/victorbueno/pad360/issues/new?template=mapping.yml) with the line it prints, or send it as a PR. |
| A bug | Open a [bug report](https://github.com/victorbueno/pad360/issues/new?template=bug.yml). Include the output of `pad360 doctor` and `pad360 list`. |
| A distro we do not cover | Package it (AUR, Nix, Alpine, Gentoo, Void, COPR, PPA...) and tell us so it goes in the README. |
| An init system other than systemd | Add a service file (OpenRC, runit, s6) under `dist/`. |
| A hardware setup (Bluetooth, other adapters, ARM boards) | Test it and report what happened, good or bad. |
| A language | Translate the README as `README.<lang>.md` and link it from the top of `README.md`. |
| A game that behaves oddly | Describe the game, the mode (`xinput`/`dinput`/`off`) and the Proton/Wine version. |
| Docs ideas | Fix a typo, add a FAQ entry, clarify a step. Small PRs are welcome. |
| Rust skills | Pick an issue labeled `good first issue`, or `pad360 learn` from the roadmap. |
| A star or a share | It helps other people with the same adapter find the project. |

## Adding or fixing a pad mapping

1. Run `pad360 learn` and press each control when asked. It prints the SDL mapping line (same format as `gamecontrollerdb.txt`, `platform:Linux`). Without it, run `pad360 list`, copy the GUID, and write the line by hand.
2. Check the pad works with the new line (`pad360 list` shows `mapping=...`).
3. Put it in `data/overrides.txt` (it wins over the embedded database) with a comment saying which pad and revision, and that you verified it on hardware.
4. Open a PR. If the entry is also wrong upstream, send it to [SDL_GameControllerDB](https://github.com/mdqinc/SDL_GameControllerDB) too.

## Code changes

```bash
cargo test                                   # no hardware needed
cargo clippy -- -D warnings && cargo fmt --check
```

- Keep PRs small and focused: one change per PR.
- Add or update a test when you change behavior. Tests must not need hardware or root.
- CLI messages and docs are in English first. Translations come after.
- To run the daemon without root, see "Development" in the README.

## Pull request checklist

- [ ] `cargo test` passes
- [ ] README or docs updated if behavior changed
- [ ] If you touched mapping or rumble: tested on a real pad (say which one)

## Security

Do not open a public issue for a security problem. Use GitHub's "Report a vulnerability" on the Security tab. The daemon runs as root, so reports about the control socket or device handling are taken seriously.

## License

By contributing you agree that your work is released under the [MIT License](LICENSE).
