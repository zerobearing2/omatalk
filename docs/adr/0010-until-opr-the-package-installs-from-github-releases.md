# Until OPR, the package installs from GitHub Releases

Amends `0009-the-omarchy-package-is-the-only-install.md`. Omatalk is still one
package, `omatalk-bin`. Only the route that delivers it changes, and only until
OPR carries it.

ADR 0009 made `omarchy pkg add omatalk-bin` the install and `omarchy update`
the upgrade. Both need OPR to merge the recipe (omacom/omarchy-pkgs#3271), and
that review has no date. Until it merges, nobody can install the package that
way, and the site redesign cannot ship, because it tells people how to install.

Now each release attaches the built package, `omatalk-bin-x86_64.pkg.tar.zst`,
with its `.sha256`. The install is one command:

```sh
curl -fsSL https://omatalk.zerobearing.com/install.sh | bash
```

`install.sh` downloads its own release's package, checks its SHA-256, runs
`sudo pacman -U` on the file, and execs `omatalk setup`. Rerunning the command
upgrades. It leaves a newer installed package alone, so it never downgrades,
and it stops when the installed version already matches. The release commit
pins `VERSION` and `PKG_SHA256` in `install.sh`, which reverses ADR 0009's "no
release commit rewrites a pin". The site and README also give the same steps by hand, for people who
will not pipe a script into bash. Uninstalling stays `omarchy pkg drop omatalk-bin`.

## Why download, then `pacman -U`

A one-URL `sudo pacman -U https://github.com/.../x.pkg.tar.zst` does not work on
stock Omarchy. Measured against a dummy package behind a redirecting local
server, with this machine's `SigLevel`: pacman follows the redirect, downloads
the package, then requires `<url>.sig` and fails with a 404 on it. Its
`RemoteFileSigLevel` defaults to `SigLevel`, which is `Required
DatabaseOptional`. A local file installs unsigned, because `LocalFileSigLevel`
is `Optional`. So the install downloads the file and installs the local copy.

That also avoids pacman's download cache, which keys remote files by URL
basename. A version-less URL would reinstall an old cached build after a
release.

## No signing

Signing would make the one-URL form work, but only after each user trusts our
key with `pacman-key --recv-keys` and `--lsign-key`. That changes the system
keyring, which this route exists to avoid. The route adds no pacman repo, no key, and
nothing in `/etc/pacman.conf`.

Instead, a release stamps the package's SHA-256 into the `install.sh` it
attaches. A corrupt or swapped download fails the check, and nothing changes.
This does not stop someone who can write to the repository's releases: they can
replace `install.sh` too. That is the trust model of the curl install this
replaces, and it is weaker than `omarchy pkg add`, which has OPR's review and
signed packages. Immutable releases and a tag ruleset on `v*` limit who and
what can change a published release.

## The exit

When OPR publishes `omatalk-bin`, switch back to `omarchy pkg add omatalk-bin`
and `omarchy update`, and retire this route. For that to work, the release's
package must never sort above the version OPR ships: the same `pkgver`,
`pkgrel=1`, and no `epoch`. `pacman -Syu` ignores a package that no sync
database carries, and `pacman -Qm` lists it as foreign. Once a repository
carries the name, `-Syu` takes it over when the repository's version is strictly
newer (read from pacman's `sync.c`, not yet run against a real OPR package).
Same name and, by P1's check, the same files, so the takeover needs no action from the user.

## Considered and rejected

- **Document `sudo pacman -U <url>`.** Fails on the default `SigLevel`, as
  measured. Other projects' docs that show it fail the same way.
- **Sign the package.** Needs a keyring change per user, as above.
- **Host a pacman repository.** A new server, a key, and a `pacman.conf` edit,
  for a route that ends when OPR merges.
- **An update notifier.** Users on this route stay on their version until they
  rerun the command. A notifier is a separate feature that OPR's `omarchy
  update` makes unnecessary.
- **Keep waiting for OPR.** The review has no date, and the site cannot ship
  without an install route.
