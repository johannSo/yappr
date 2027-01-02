# Releasing a version

GitHub builds the archive and the packages when you push a version tag, and
signs the archive. Yappr only installs archives signed with your key, so you
have to make one first. Until then it doesn't look for updates at all, and the
release workflow stops before it builds anything.

## Once: make the key

You need [minisign](https://jedisct1.github.io/minisign/). On Arch:

```bash
sudo pacman -S minisign
```

Make a key pair without a password. The password would have to lie next to the
key in GitHub anyway.

```bash
minisign -G -E -W -p yappr.pub -s yappr.key
```

1. **Public key.** Open `yappr.pub`. It has two lines. Add the second one, which
   starts with `RW`, to the end of `assets/release-key.pub` and commit that.
   If it starts with something else, it's the wrong kind: Yappr needs Ed25519,
   and minisign 2 makes others unless it's told `-E`. Older versions don't know
   `-E` and don't need it.
2. **Private key.** On GitHub, open Settings → Secrets and variables → Actions →
   New repository secret. Name it `MINISIGN_KEY` and paste all of `yappr.key`.
3. Keep `yappr.key` somewhere safe, outside this repository. If you lose it,
   installed copies can't update themselves any more and everyone has to install
   by hand once. If someone else gets it, they can sign updates.

Copies built before the public key was in the repository never update
themselves, so commit it before your first release.

## Once: the key for Android

Android only installs apps that are signed, and updates only with the same key.
Make one, with a password of your own:

```bash
keytool -genkeypair -keystore yappr-android.jks -alias yappr -keyalg RSA -keysize 4096 -validity 10000 -dname CN=Yappr
```

Add two secrets on GitHub, the same way as above. `ANDROID_KEYSTORE` is what this
prints, `ANDROID_KEYSTORE_PASSWORD` is the password:

```bash
base64 -w0 yappr-android.jks
```

Keep the file and the password somewhere safe, outside this repository. If you
lose them, everyone has to uninstall the app and loses its history before they
can install a new version.

## Each time

1. Raise `version` in `Cargo.toml`, run `cargo check` so that `Cargo.lock`
   follows, raise `pkgver` in `packaging/PKGBUILD`, raise the version of the phone
   app in `mobile/package.json`, `mobile/src-tauri/tauri.conf.json` and
   `mobile/src-tauri/Cargo.toml`, and commit.
2. Push that commit with a tag of the same version, such as `v1.1.0`:

   ```bash
   git tag v1.1.0 && git push origin v1.1.0
   ```

3. The workflow in `.github/workflows/release.yml` checks that tag and version
   agree, runs the tests, builds, and makes a **draft** release with
   `yappr-1.1.0-x86_64-linux.tar.gz`, its `.minisig`, a package each for
   Ubuntu, Fedora and Arch, and an AppImage. All of them but the archive were
   started on a fresh system of every kind by then.
4. Try the archive, then publish the draft. Only then do installed copies see
   it.

To add packages to a version that is out already, start the workflow by hand. It
only adds what the release doesn't have yet. To replace a file, delete it from
the release first:

```bash
gh workflow run release.yml -f tag=v1.1.0
```

A version that isn't finished, such as `1.1.0-beta.1`, is never offered as an
update.

`.github/workflows/android.yml` builds and signs the phone app for the same tag
and adds `yappr-1.1.0-android.apk` to the draft. For a version that is out
already:

```bash
gh workflow run android.yml -f tag=v1.1.0
```

## The container image

The release workflow also makes the image from the package for Ubuntu, starts it,
and pushes it as `ghcr.io/vectrumcc/yappr:1.1.0`, with the workflow's own token.
Once you publish the draft, `.github/workflows/image.yml` points `latest` to it.
Nothing waits for the image: if its job fails, the release is still complete. Run
the failed job again from its page, and after publishing also the one of
`image.yml`. For versions up to 1.4.0 it always fails, because they can't run in a
container yet. A version's tag is never replaced. To do that, delete the version
from the package first.

**Once, after the first image:** GitHub may keep it private. Open the package
`yappr` on your profile, then Package settings → Change visibility → Public. If the
job isn't allowed to push, add this repository there under "Manage Actions access"
with the role Write.

`packaging/container/Dockerfile` describes the image, `collect.sh` next to it what
it takes from Debian, and `scripts/try-image.sh` tries it:

```bash
scripts/try-image.sh yappr:1.1.0 1.1.0
```

## The packages and the AppImage

All of them are made from one build on Ubuntu 22.04, the oldest system they are
for: a program needs a glibc at least as new as the one it was built with.
`scripts/build-machine.sh` prepares that system, `scripts/packages.sh` makes the
packages and the AppImage, `packaging/nfpm.yaml` says what is in the packages and
what they need, and `scripts/try-package.sh` and `scripts/try-appimage.sh` try
them. New systems go into the list in the workflow. None of them is signed.

`packaging/AppRun` starts the AppImage and says what it puts into the home
directory, and why.

## What Yappr checks

- The signature has to be made with the key it was built with.
- The signed comment has to name exactly this version and `x86_64-linux`, so an
  old archive can't pass as a new one.
- The version has to be newer than the one running.
- The new program has to start and say its version before anything changes.

A paired computer that asks another one to update sends only a version number.
The other one downloads and checks everything itself.
