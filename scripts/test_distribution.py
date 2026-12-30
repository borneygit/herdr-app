"""Distribution architecture guards, without downloads or release builds.

Run: uv run --no-project python -m unittest discover -s scripts -p test_distribution.py
"""

import hashlib
import os
import plistlib
import shutil
import tarfile
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parent.parent


class DistributionTests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.TemporaryDirectory(prefix="orbit-distribution-")
        self.addCleanup(self.work.cleanup)
        self.bin = Path(self.work.name)
        self.stub("uname", 'case "$1" in -s) echo "$TEST_OS";; -m) echo "$TEST_ARCH";; esac')
        self.stub("curl", 'echo "unexpected download" >&2; exit 97')
        self.stub("cargo", 'echo "unexpected build" >&2; exit 97')
        self.stub("sysctl", 'exit 1')

    def stub(self, name, body):
        path = self.bin / name
        path.write_text("#!/bin/sh\n" + body + "\n")
        path.chmod(0o755)
        return path

    def run_script(self, script, os_name, arch, *args, **overrides):
        env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", TEST_OS=os_name, TEST_ARCH=arch)
        for name, value in overrides.items():
            if value is None:
                env.pop(name, None)
            else:
                env[name] = value
        return subprocess.run(
            [str(ROOT / script), *args], cwd=ROOT, env=env,
            capture_output=True, text=True, check=False,
        )

    def isolated_installer(self):
        script = (ROOT / "distribution/install.sh").read_text()
        # Keep the test independent of any Orbit.app installed on the host.
        script = script.replace(
            " /Applications/Orbit.app; do",
            f' "{self.bin}/system/Applications/Orbit.app"; do',
        )
        return script

    def test_intel_mac_installer_selects_macos_x86_64(self):
        for arch in ("x86_64", "amd64"):
            with self.subTest(arch=arch):
                self.stub("sysctl", "echo 0")
                self.stub("curl", '''while [ "$#" -gt 0 ]; do
  if [ "$1" = -o ]; then
    printf '%s' '{"version":"test","macos-x86_64":{"url":"test","sha256":"test"}}' > "$2"
    exit 0
  fi
  shift
done
exit 97''')
                result = self.run_script(
                    "distribution/install.sh", "Darwin", arch, ORBIT_RELEASES_URL="https://releases.example",
                )
                self.assertEqual(result.returncode, 1)
                self.assertIn("Installing Orbit test for macos-x86_64", result.stdout)
                self.assertIn("download is damaged", result.stderr)

    def test_windows_shells_are_pointed_at_the_powershell_installer(self):
        for os_name in ("MINGW64_NT-10.0-26300", "MSYS_NT-10.0-26300", "CYGWIN_NT-10.0-26300"):
            with self.subTest(os_name=os_name):
                result = self.run_script("distribution/install.sh", os_name, "x86_64")
                self.assertEqual(result.returncode, 1)
                self.assertIn('irm "$env:ORBIT_RELEASES_URL/app/install.ps1" | iex', result.stderr)
                self.assertNotIn("unexpected download", result.stderr)

    def test_unknown_os_installer_names_it(self):
        result = self.run_script("distribution/install.sh", "FreeBSD", "x86_64")
        self.assertEqual(result.returncode, 1)
        self.assertIn("no build for FreeBSD", result.stderr)
        self.assertNotIn("unexpected download", result.stderr)

    def test_rosetta_mac_installer_uses_arm64(self):
        for key in ("hw.optional.arm64", "sysctl.proc_translated"):
            with self.subTest(key=key):
                self.stub("sysctl", f'[ "$2" = "{key}" ] && echo 1')
                self.stub("curl", '''while [ "$#" -gt 0 ]; do
  if [ "$1" = -o ]; then
    printf '%s' '{"version":"test","macos-aarch64":{"url":"test","sha256":"test"}}' > "$2"
    exit 0
  fi
  shift
done
exit 97''')
                result = self.run_script(
                    "distribution/install.sh", "Darwin", "x86_64", ORBIT_RELEASES_URL="https://releases.example",
                )
                self.assertEqual(result.returncode, 1)
                self.assertIn("Installing Orbit test for macos-aarch64", result.stdout)
                self.assertIn("download is damaged", result.stderr)
                self.assertNotIn("Intel Macs", result.stderr)

    def download_url(self, url, releases="https://releases.example", installed=False):
        """The URL install.sh downloads the app from, for a manifest giving `url`."""
        home = Path(self.work.name) / "home"
        data = home / ".local/share"
        shutil.rmtree(data / "orbit", ignore_errors=True)
        (data / "orbit" if installed else data).mkdir(parents=True, exist_ok=True)
        log = Path(self.work.name) / "urls"
        log.unlink(missing_ok=True)
        manifest = Path(self.work.name) / "latest.json"
        manifest.write_text('{"version":"1.0.0","targets":{"linux-x86_64":{"url":"%s","sha256":"x"}}}' % url)
        self.stub("curl", f'''out=; url=; prev=
for a; do
  if [ "$prev" = -o ]; then out=$a; else case $a in -*) ;; *) url=$a ;; esac; fi
  prev=$a
done
echo "$url" >> "{log}"
case $url in */latest.json) cp "{manifest}" "$out"; exit 0 ;; esac
exit 22''')
        env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", TEST_OS="Linux", TEST_ARCH="x86_64",
                   HOME=str(home), XDG_DATA_HOME=str(data), ORBIT_RELEASES_URL=releases)
        installer = self.bin / "install.sh"
        installer.write_text(self.isolated_installer())
        result = subprocess.run(["sh", str(installer)], cwd=ROOT, env=env,
                                capture_output=True, text=True, check=False)
        self.assertIn("download failed", result.stderr)
        return log.read_text().splitlines()[-1]

    def test_installer_marks_plain_release_downloads_for_the_counter(self):
        r = "https://releases.example"
        tarball = f"{r}/app/1.0.0/orbit-linux-x86_64.tar.gz"
        self.assertEqual(self.download_url(tarball), f"{tarball}?src=install")
        self.assertEqual(self.download_url(tarball, installed=True), f"{tarball}?src=reinstall")
        # A mirror's query (a signed URL) or fragment, or another host: exactly as given.
        for url in (f"{tarball}?sig=a%2Fb&exp=1", f"{tarball}?src=update", f"{tarball}#x",
                    "https://mirror.example/app/1.0.0/orbit-linux-x86_64.tar.gz",
                    "https://releases.example.evil/app/1.0.0/orbit-linux-x86_64.tar.gz"):
            with self.subTest(url=url):
                self.assertEqual(self.download_url(url), url)
        # A test server elsewhere marks its own URLs.
        local = "http://127.0.0.1:8000/e2e"
        self.assertEqual(self.download_url(f"{local}/app/1.0.0/a.tar.gz", releases=local), f"{local}/app/1.0.0/a.tar.gz?src=install")

    def test_linux_installer_installs_orbit_and_passes_release_url_to_core(self):
        home = self.bin / "home"
        data = home / "data"
        source = self.bin / "source/orbit"
        source.mkdir(parents=True)
        (source / "orbit").write_bytes(b"test binary")
        (source / "orbit.svg").write_text("<svg/>")
        archive = self.bin / "orbit-linux-x86_64.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(source, arcname="orbit")
        releases = "https://releases.example"
        sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        manifest = self.bin / "manifest.json"
        manifest.write_text(
            f'{{"version":"1.0.0","targets":{{"linux-x86_64":{{"url":"{releases}/{archive.name}","sha256":"{sha}"}}}}}}'
        )
        core_installer = self.bin / "core-install.sh"
        core_installer.write_text('printf "%s\\n" "$HERDR_RELEASES_URL" "$HC_INSTALL_DIR" > "$HOME/core.log"\n')
        # Limit PATH so a core installed on the test host cannot skip the fixture.
        for tool in ("sh", "tar", "mktemp", "tr", "sed", "cut", "rm", "mkdir", "mv", "ln", "cp", "cat"):
            (self.bin / tool).symlink_to(shutil.which(tool))
        checksum = "sha256sum" if shutil.which("sha256sum") else "shasum"
        (self.bin / checksum).symlink_to(shutil.which(checksum))
        installer = self.stub("install.sh", self.isolated_installer())
        for override, core_releases in (
            (None, "https://releases.herdr.dev"),
            ("https://core.example/", "https://core.example"),
        ):
            with self.subTest(core_releases=core_releases):
                shutil.rmtree(home, ignore_errors=True)
                self.stub("curl", f'''case "$2" in
  "{releases}/app/latest.json") cp "{manifest}" "$4" ;;
  "{releases}/{archive.name}?src=install") cp "{archive}" "$4" ;;
  "{core_releases}/core/install.sh") cat "{core_installer}" ;;
  *) exit 97 ;;
esac''')
                result = self.run_script(
                    installer, "Linux", "x86_64",
                    PATH=str(self.bin), HOME=str(home), XDG_DATA_HOME=str(data),
                    ORBIT_RELEASES_URL=releases, HERDR_RELEASES_URL=override,
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn("Orbit is installed", result.stdout)
                self.assertEqual((home / ".local/bin/orbit").readlink(), data / "orbit/orbit")
                self.assertEqual((data / "icons/hicolor/scalable/apps/orbit.svg").read_text(), "<svg/>")
                desktop = (data / "applications/orbit.desktop").read_text().splitlines()
                for line in ("Name=Orbit", f"Exec={home}/.local/bin/orbit", "Icon=orbit", "StartupWMClass=orbit"):
                    self.assertIn(line, desktop)
                self.assertEqual(
                    (home / "core.log").read_text().splitlines(), [core_releases, str(home / ".local/bin")],
                )

    def mac_installer(self, signature, status, verify_status=0):
        home = self.bin / "home"
        (home / ".local/bin").mkdir(parents=True)
        (home / ".local/bin/herdr-core").touch()
        source = self.bin / "source/Orbit.app/Contents"
        (source / "MacOS").mkdir(parents=True)
        (source / "MacOS/Orbit").write_bytes(b"test binary")
        plist = plistlib.dumps({"CFBundleIdentifier": "xyz.orbit.app", "CFBundleExecutable": "Orbit"})
        (source / "Info.plist").write_bytes(plist)
        archive = self.bin / "release.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            tar.add(source.parent, arcname="Orbit.app")
        sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        manifest = self.bin / "manifest.json"
        manifest.write_text('{"version":"1.0.0","targets":{"macos-aarch64":{"url":"release","sha256":"%s"}}}' % sha)
        self.stub("curl", f'''url=; out=; prev=
for a; do
  if [ "$prev" = -o ]; then out=$a; else case $a in -*) ;; *) url=$a ;; esac; fi
  prev=$a
done
case $url in */latest.json) cp "{manifest}" "$out" ;; release) cp "{archive}" "$out" ;; *) exit 97 ;; esac''')
        installed = home / "Applications/Orbit.app/Contents/Info.plist"
        installed.parent.mkdir(parents=True)
        installed.write_bytes(b"previous installed app")
        fixture = self.bin / "signature.txt"
        fixture.write_text(signature)
        log = self.bin / "codesign.log"
        self.stub("codesign", f'''echo "$*" >> "{log}"
case "$1" in
  -dvv) cat "{fixture}" >&2; exit {status} ;;
  --verify) exit {verify_status} ;;
  --force) exit 0 ;;
  *) exit 97 ;;
esac''')
        plist_log = self.bin / "plist.log"
        self.stub("PlistBuddy", f'''echo "$*" >> "{plist_log}"
printf 'dev PATH added' >> "$3"''')
        # Remap only the system tools in a scratch copy; production uses absolute paths.
        script = self.isolated_installer()
        self.assertNotIn("\n    codesign ", script)
        script = script.replace("/usr/bin/codesign", str(self.bin / "codesign"))
        script = script.replace("/usr/libexec/PlistBuddy", str(self.bin / "PlistBuddy"))
        script = script.replace(
            "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister",
            "/usr/bin/true",
        )
        installer = self.bin / "install.sh"
        installer.write_text(script)
        env = dict(os.environ, PATH=f"{self.bin}:{os.environ['PATH']}", TEST_OS="Darwin",
                   TEST_ARCH="arm64", HOME=str(home), ORBIT_RELEASES_URL="https://releases.example")
        result = subprocess.run(["sh", str(installer)], cwd=ROOT, env=env,
                                capture_output=True, text=True, check=False)
        if result.returncode == 0:
            cli = home / ".local/bin/orbit"
            self.assertEqual(cli.readlink(), installed.parent / "MacOS/Orbit")
            self.assertEqual(cli.read_bytes(), b"test binary")
        return result, installed.read_bytes(), log.read_text().splitlines(), plist_log.exists(), plist

    def test_mac_installer_preserves_certificate_signed_bundle(self):
        fixture = (ROOT / "scripts/fixtures/codesign/developer-id.txt").read_text()
        result, installed, calls, edited, plist = self.mac_installer(fixture, 0)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(installed, plist)
        self.assertFalse(edited)
        self.assertEqual(len(calls), 2)
        self.assertTrue(calls[0].startswith("-dvv "))
        self.assertTrue(calls[1].startswith("--verify --deep --strict "))

    def test_mac_installer_prepares_adhoc_bundle(self):
        self.check_dev_installer("adhoc", 0)

    def test_mac_installer_prepares_unsigned_bundle(self):
        self.check_dev_installer("unsigned", 1)

    def check_dev_installer(self, fixture_name, status):
        fixture = (ROOT / f"scripts/fixtures/codesign/{fixture_name}.txt").read_text()
        result, installed, calls, edited, plist = self.mac_installer(fixture, status)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(installed, plist + b"dev PATH added")
        self.assertTrue(edited)
        self.assertEqual(len(calls), 2)
        self.assertTrue(calls[1].startswith("--force --sign - "))

    def test_mac_installer_unknown_signature_leaves_installed_app_untouched(self):
        result, installed, calls, edited, _ = self.mac_installer("codesign: internal error", 1)
        self.assertEqual(result.returncode, 1)
        self.assertIn("cannot determine app signature: codesign: internal error", result.stderr)
        self.assertEqual(installed, b"previous installed app")
        self.assertFalse(edited)
        self.assertEqual(len(calls), 1)
        self.assertTrue(calls[0].startswith("-dvv "))

    def test_mac_installer_invalid_release_leaves_installed_app_untouched(self):
        fixture = (ROOT / "scripts/fixtures/codesign/developer-id.txt").read_text()
        result, installed, calls, edited, _ = self.mac_installer(fixture, 0, verify_status=1)
        self.assertEqual(result.returncode, 1)
        self.assertIn("invalid app signature", result.stderr)
        self.assertEqual(installed, b"previous installed app")
        self.assertFalse(edited)
        self.assertEqual(len(calls), 2)
        self.assertTrue(calls[1].startswith("--verify --deep --strict "))

    def test_intel_mac_package_builds_x86_64(self):
        for args in ((), ("x86_64-apple-darwin",)):
            with self.subTest(args=args):
                result = self.run_script("scripts/package", "Darwin", "x86_64", *args)
                self.assertEqual(result.returncode, 97)
                self.assertIn("unexpected build", result.stderr)

    def test_supported_installers_still_try_download(self):
        for os_name, arch in (("Darwin", "arm64"), ("Darwin", "x86_64"), ("Linux", "x86_64"), ("Linux", "aarch64")):
            with self.subTest(os=os_name, arch=arch):
                result = self.run_script(
                    "distribution/install.sh", os_name, arch, ORBIT_RELEASES_URL="https://releases.example",
                )
                self.assertEqual(result.returncode, 1)
                self.assertIn("unexpected download", result.stderr)
                self.assertNotIn("Intel Macs", result.stderr)

    def test_installer_requires_orbit_releases_url(self) -> None:
        curl_log = self.bin / "curl.log"
        self.stub("curl", f'touch "{curl_log}"; exit 97')
        for releases in (None, ""):
            with self.subTest(releases=releases):
                result = self.run_script("distribution/install.sh", "Linux", "x86_64", ORBIT_RELEASES_URL=releases)
                self.assertEqual(result.returncode, 1)
                self.assertIn("ORBIT_RELEASES_URL", result.stderr)
                self.assertFalse(curl_log.exists())

    def test_packages_keep_full_notices_on_every_platform(self):
        checkout = self.bin / "checkout"
        for path in [
            "Cargo.toml", "LICENSE", "THIRD-PARTY-NOTICES", "scripts/package",
            "assets/icons/orbit-ui-icon-clean.svg", "assets/icons/Orbit.icns",
            "distribution/uninstall.ps1",
        ]:
            destination = checkout / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / path, destination)
        sign = checkout / "scripts/mac-sign"
        sign.write_text("#!/bin/sh\nexit 0\n")
        sign.chmod(0o755)
        release = checkout / "target/release"
        release.mkdir(parents=True)
        for name in ("orbit", "orbit.exe"):
            (release / name).write_bytes(b"test binary")
        self.stub("cargo", '[ -z "${ORBIT_RELEASE+x}" ] && [ "$ORBIT_SEALED" = 1 ]')
        for os_name, arch, target, prefix in (
            ("Linux", "x86_64", "linux-x86_64", "orbit"),
            ("Darwin", "arm64", "macos-aarch64", "Orbit.app/Contents/Resources"),
            ("MINGW64_NT", "x86_64", "windows-x86_64", "orbit"),
        ):
            with self.subTest(target=target):
                result = self.run_script(checkout / "scripts/package", os_name, arch, ORBIT_SEALED="1", ORBIT_RELEASE=None)
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                with tarfile.open(checkout / f"dist/orbit-{target}.tar.gz") as archive:
                    if os_name == "Darwin":
                        plist = plistlib.load(archive.extractfile("Orbit.app/Contents/Info.plist"))
                        self.assertEqual(plist["CFBundleIdentifier"], "xyz.orbit.app")
                        for key in ("CFBundleExecutable", "CFBundleName", "CFBundleDisplayName"):
                            self.assertEqual(plist[key], "Orbit")
                        self.assertEqual(archive.extractfile("Orbit.app/Contents/MacOS/Orbit").read(), b"test binary")
                    else:
                        binary = "orbit.exe" if os_name.startswith("MINGW") else "orbit"
                        self.assertEqual(archive.extractfile(f"orbit/{binary}").read(), b"test binary")
                        self.assertEqual(
                            archive.extractfile("orbit/orbit.svg").read(),
                            (ROOT / "assets/icons/orbit-ui-icon-clean.svg").read_bytes(),
                        )
                    for name in ("LICENSE", "THIRD-PARTY-NOTICES"):
                        self.assertEqual(
                            archive.extractfile(f"{prefix}/{name}").read(),
                            (ROOT / name).read_bytes(),
                        )
                    if target == "windows-x86_64":
                        self.assertEqual(
                            archive.extractfile(f"{prefix}/uninstall.ps1").read(),
                            (ROOT / "distribution/uninstall.ps1").read_bytes(),
                        )
        self.stub("cargo", 'echo "unexpected build" >&2; exit 97')
        for name in ("LICENSE", "THIRD-PARTY-NOTICES"):
            notice = checkout / name
            original = notice.read_bytes()
            for state in ("empty", "missing"):
                with self.subTest(notice=name, state=state):
                    if state == "empty":
                        notice.write_bytes(b"")
                    else:
                        notice.unlink()
                    result = self.run_script(checkout / "scripts/package", "Linux", "x86_64")
                    self.assertEqual(result.returncode, 1)
                    self.assertIn(f"{name} is missing or empty", result.stderr)
                    self.assertNotIn("unexpected build", result.stderr)
            notice.write_bytes(original)

    def test_supported_packages_still_try_build(self):
        for os_name, arch in (("Darwin", "arm64"), ("Darwin", "x86_64"), ("Linux", "x86_64"), ("Linux", "aarch64")):
            with self.subTest(os=os_name, arch=arch):
                result = self.run_script("scripts/package", os_name, arch)
                self.assertEqual(result.returncode, 97)
                self.assertIn("unexpected build", result.stderr)
                self.assertNotIn("Intel Macs", result.stderr)

    def make_install_macos_checkout(self):
        checkout = self.bin / "install-checkout"
        for path in ("scripts/install-macos", "scripts/macos-entitlements.plist", "assets/icons/Orbit.icns"):
            destination = checkout / path
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / path, destination)
        release = checkout / "target/release"
        release.mkdir(parents=True, exist_ok=True)
        binary = release / "orbit"
        binary.write_bytes(b"test orbit binary")
        binary.chmod(0o755)
        return checkout

    def setup_signing_stubs(self, identities_output):
        codesign_log = self.bin / "codesign.log"
        codesign_log.unlink(missing_ok=True)
        lsreg_log = self.bin / "lsregister.log"
        lsreg_log.unlink(missing_ok=True)
        self.stub("codesign", f'printf "%s\\n" "$*" >> "{codesign_log}"\nexit 0')
        self.stub("lsregister", f'printf "%s\\n" "$*" >> "{lsreg_log}"\nexit 0')
        identities_file = self.bin / "identities.txt"
        identities_file.write_text(identities_output)
        self.stub("security", f'''if [ "$1" = find-identity ]; then
  cat "{identities_file}"
  exit 0
fi
echo "unexpected security call: $*" >&2
exit 97''')
        return codesign_log, lsreg_log

    def test_install_macos_prefers_developer_id_then_apple_development(self):
        checkout = self.make_install_macos_checkout()
        app = self.bin / "out/Orbit.app"
        bin_dir = self.bin / "out/bin"
        cases = (
            (
                "developer_id_preferred",
                '  1) 1111111111111111111111111111111111111111 "Apple Development: Test (AAA)"\n'
                '  2) 2222222222222222222222222222222222222222 "Developer ID Application: Test (BBB)"\n'
                '     2 valid identities found\n',
                "2222222222222222222222222222222222222222",
                True,
            ),
            (
                "apple_development_fallback",
                '  1) 3333333333333333333333333333333333333333 "Apple Development: Test (AAA)"\n'
                '     1 valid identities found\n',
                "3333333333333333333333333333333333333333",
                False,
            ),
        )
        for label, identities, expected_id, expect_timestamp in cases:
            with self.subTest(label=label):
                codesign_log, lsreg_log = self.setup_signing_stubs(identities)
                result = self.run_script(
                    checkout / "scripts/install-macos", "Darwin", "arm64",
                    ORBIT_INSTALL_APP=str(app),
                    ORBIT_INSTALL_BIN_DIR=str(bin_dir),
                    ORBIT_SKIP_BUILD="1",
                    ORBIT_LSREGISTER=str(self.bin / "lsregister"),
                    ORBIT_CODESIGN_IDENTITY=None,
                )
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                calls = codesign_log.read_text().splitlines()
                self.assertEqual(len(calls), 2, calls)
                self.assertIn("--options runtime", calls[0])
                self.assertIn("--entitlements", calls[0])
                self.assertIn("macos-entitlements.plist", calls[0])
                self.assertIn(f"--sign {expected_id} {app}", calls[0])
                self.assertEqual("--timestamp" in calls[0], expect_timestamp)
                self.assertEqual(calls[1], f"--verify --deep --strict {app}")
                self.assertEqual(lsreg_log.read_text().splitlines(), [f"-f {app}"])

    def test_install_macos_falls_back_to_adhoc_with_macos26_warning(self):
        checkout = self.make_install_macos_checkout()
        app = self.bin / "out/Orbit.app"
        bin_dir = self.bin / "out/bin"
        codesign_log, _ = self.setup_signing_stubs("     0 valid identities found\n")
        result = self.run_script(
            checkout / "scripts/install-macos", "Darwin", "arm64",
            ORBIT_INSTALL_APP=str(app),
            ORBIT_INSTALL_BIN_DIR=str(bin_dir),
            ORBIT_SKIP_BUILD="1",
            ORBIT_LSREGISTER=str(self.bin / "lsregister"),
            ORBIT_CODESIGN_IDENTITY=None,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(codesign_log.read_text().splitlines(), [f"--force --sign - {app}"])
        self.assertIn("macOS 26", result.stderr)
        self.assertIn("ORBIT_CODESIGN_IDENTITY", result.stderr)

    def test_install_macos_respects_explicit_identity_override(self):
        checkout = self.make_install_macos_checkout()
        app = self.bin / "out/Orbit.app"
        bin_dir = self.bin / "out/bin"
        identities = (
            '  1) 2222222222222222222222222222222222222222 "Developer ID Application: Test (BBB)"\n'
            '     1 valid identities found\n'
        )
        with self.subTest(override="explicit_identity"):
            codesign_log, _ = self.setup_signing_stubs(identities)
            result = self.run_script(
                checkout / "scripts/install-macos", "Darwin", "arm64",
                ORBIT_INSTALL_APP=str(app),
                ORBIT_INSTALL_BIN_DIR=str(bin_dir),
                ORBIT_SKIP_BUILD="1",
                ORBIT_LSREGISTER=str(self.bin / "lsregister"),
                ORBIT_CODESIGN_IDENTITY="CUSTOM_HASH",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            calls = codesign_log.read_text().splitlines()
            self.assertEqual(len(calls), 2, calls)
            self.assertIn("--options runtime", calls[0])
            self.assertNotIn("--timestamp", calls[0])
            self.assertIn(f"--sign CUSTOM_HASH {app}", calls[0])
            self.assertEqual(calls[1], f"--verify --deep --strict {app}")

        with self.subTest(override="force_adhoc"):
            codesign_log, _ = self.setup_signing_stubs(identities)
            result = self.run_script(
                checkout / "scripts/install-macos", "Darwin", "arm64",
                ORBIT_INSTALL_APP=str(app),
                ORBIT_INSTALL_BIN_DIR=str(bin_dir),
                ORBIT_SKIP_BUILD="1",
                ORBIT_LSREGISTER=str(self.bin / "lsregister"),
                ORBIT_CODESIGN_IDENTITY="-",
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(codesign_log.read_text().splitlines(), [f"--force --sign - {app}"])
            self.assertIn("macOS 26", result.stderr)

    def test_mac_sign_supports_local_identity_and_preserves_adhoc_default(self):
        app = self.bin / "Orbit.app"
        app.mkdir(exist_ok=True)
        with self.subTest(mode="default_adhoc"):
            codesign_log, _ = self.setup_signing_stubs("")
            result = self.run_script(
                "scripts/mac-sign", "Darwin", "arm64", str(app),
                APPLE_CERTIFICATE_P12=None,
                APPLE_CERTIFICATE_PASSWORD=None,
                ORBIT_CODESIGN_IDENTITY=None,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertEqual(codesign_log.read_text().splitlines(), [f"--force --sign - {app}"])
            self.assertIn("ORBIT_CODESIGN_IDENTITY", result.stderr)

        with self.subTest(mode="local_apple_development"):
            codesign_log, _ = self.setup_signing_stubs("")
            identity = "Apple Development: Test (AAA)"
            result = self.run_script(
                "scripts/mac-sign", "Darwin", "arm64", str(app),
                APPLE_CERTIFICATE_P12=None,
                APPLE_CERTIFICATE_PASSWORD=None,
                ORBIT_CODESIGN_IDENTITY=identity,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            calls = codesign_log.read_text().splitlines()
            self.assertEqual(len(calls), 2, calls)
            self.assertIn("--options runtime", calls[0])
            self.assertNotIn("--timestamp", calls[0])
            self.assertIn("macos-entitlements.plist", calls[0])
            self.assertIn(f"--sign {identity} {app}", calls[0])
            self.assertEqual(calls[1], f"--verify --deep --strict {app}")

        with self.subTest(mode="local_developer_id"):
            codesign_log, _ = self.setup_signing_stubs("")
            identity = "Developer ID Application: Test (BBB)"
            result = self.run_script(
                "scripts/mac-sign", "Darwin", "arm64", str(app),
                APPLE_CERTIFICATE_P12=None,
                APPLE_CERTIFICATE_PASSWORD=None,
                ORBIT_CODESIGN_IDENTITY=identity,
            )
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            calls = codesign_log.read_text().splitlines()
            self.assertEqual(len(calls), 2, calls)
            self.assertIn("--options runtime", calls[0])
            self.assertIn("--timestamp", calls[0])
            self.assertIn(f"--sign {identity} {app}", calls[0])
            self.assertEqual(calls[1], f"--verify --deep --strict {app}")


if __name__ == "__main__":
    unittest.main()
