"""Plan a release and validate the locally signed packages from the release workflow.

  plan [--server-only] [--dry-run]  main's tests are green, the build was raised, the notes are new; picks
                        the tag (a dry run only warns about the build and the notes)
  host                  puts the pinned sixm_host.dll in release-out when its source hasn't changed
  stage <tag> <download directory> <key path>  sign and check the reviewed workflow artifacts locally
  check <tag> <build>   the last look before publishing: every file there, signed, packed and pinned right

Each step stops with a plain reason when something isn't ready. Nothing here uploads anything.
"""
import shutil, tarfile
from pathlib import Path
import hashlib, io, json, os, re, subprocess, sys, urllib.request, zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'release-out')
TARGET = os.path.join(os.environ.get('CARGO_TARGET_DIR') or os.path.join(ROOT, 'target'), 'release')
NOTES = os.path.join(ROOT, '.github', 'release-notes.md')
# Where the release page's notes start, after the download guide (release.yml writes it).
NOTES_MARK = '<!-- release notes -->'
REPO = os.environ.get('GITHUB_REPOSITORY', 'MP-Framework/Multiplayer-Framework')
FILES = ['sixm.dll', 'sixm_host.dll', 'sixm-server.exe', 'sixm-mod-p11.zip', 'sixm-server-p11.zip',
         'sixm-voice-resource.zip', 'SixM-Windows-Launcher.zip', 'update.json', 'update.sig']
# What the host is built from: unchanged since the release that first shipped it means that release's file is reused.
HOST_SOURCES = ['mods/sixm-host', 'crates/solo-gpu', 'crates/solo-hle', 'crates/larp-loader', 'crates/larp-game']


def run(*args):
    return subprocess.run(args, capture_output=True, text=True, encoding='utf-8', cwd=ROOT, check=True).stdout.strip()


def fail(why):
    print(f'::error::{why}')
    sys.exit(1)


def output(name, value):
    print(f'{name}: {value}')
    if os.environ.get('GITHUB_OUTPUT'):
        with open(os.environ['GITHUB_OUTPUT'], 'a', encoding='utf-8') as f:
            f.write(f'{name}={value}\n')


def sha(data):
    return hashlib.sha256(data).hexdigest()


def source_build():
    text = open(os.path.join(ROOT, 'mods/sixm/src/update.rs'), encoding='utf-8').read()
    return int(re.search(r'pub const BUILD: u32 = (\d+)', text)[1])


def next_release(last, tags):
    # Imported source tags can exist before the first published release.
    count = max((int(t[4:]) for t in tags if re.fullmatch(r'p11\.\d+', t)), default=0)
    if not last:
        return f'p11.{count + 1}', 0
    tag = re.fullmatch(r'p11\.(\d+)', last['tagName'])
    build = re.search(r'build (\d+)', last['name'])
    if not tag or not build:
        fail('Check the latest release protocol and build number before publishing.')
    return f'p11.{max(count, int(tag[1])) + 1}', int(build[1])


def plan(server_only, dry):
    stop = (lambda why: print(f'::warning::(dry run) {why}')) if dry else fail
    head = run('git', 'rev-parse', 'HEAD')
    runs = json.loads(run('gh', 'api', f'repos/{REPO}/commits/{head}/check-runs?check_name=test'))['check_runs']
    if not runs or any(r.get('conclusion') != 'success' for r in runs):
        fail("main's `test` check isn't green on this commit (yet). Wait for it, then press the button again.")
    releases = json.loads(run('gh', 'release', 'list', '--repo', REPO, '--exclude-drafts',
                              '--exclude-pre-releases', '-L', '1', '--json', 'tagName,name'))
    last = releases[0] if releases else None
    if not last and server_only:
        fail('The first release must include the client.')
    tag, old = next_release(last, run('git', 'tag', '--list', 'p11.*').splitlines())
    build = source_build()
    if server_only and build != old:
        stop(f'"server only" keeps the build number, but the source says {build} and the last release {old}.')
    if not server_only and build <= old:
        stop(f'BUILD in mods/sixm/src/update.rs is still {build} (the last release is build {old}). '
             'Raise it by one in a pull request first, or run with "server only" if only the server changed.')
    notes = open(NOTES, encoding='utf-8').read().strip() if os.path.exists(NOTES) else ''
    if len(notes) < 80:
        stop('Write the release notes in .github/release-notes.md (in a pull request) first.')
    last_notes = run('gh', 'release', 'view', last['tagName'], '--repo', REPO, '--json', 'body', '--jq', '.body') if last else ''
    # The published page is the download guide, NOTES_MARK, then the notes: compare the notes only,
    # whatever the guide said then.
    if NOTES_MARK in last_notes:
        last_notes = last_notes.split(NOTES_MARK, 1)[1]
    if notes == last_notes.strip():
        stop(f'.github/release-notes.md still holds the notes of {last["tagName"]}. Write the new ones first.')
    output('tag', tag)
    output('build', build)
    output('title', f'{tag} (build {build})')
    output('commit', head)


def host():
    source = json.load(open(os.path.join(ROOT, 'apps/sixm-launcher/host-source.json'), encoding='utf-8'))
    pin = open(os.path.join(ROOT, 'apps/sixm-launcher/host.sha256'), encoding='ascii').read().strip()
    changed = subprocess.run(['git', 'diff', '--quiet', source['source_ref'], 'HEAD', '--', *HOST_SOURCES], cwd=ROOT).returncode
    if changed:
        fail(f"The host's source changed since {source['source_ref']}, so this release needs a new sixm_host.dll and a new pin "
             '(apps/sixm-launcher/host.sha256 and host-source.json). The button only reuses a pinned host: '
             'make this release by hand on the maintainer PC.')
    with urllib.request.urlopen(source['asset_url'], timeout=60) as response:
        data = response.read()
    if sha(data) != pin:
        fail(f"The host at {source['asset_url']} isn't the pinned one.")
    os.makedirs(OUT, exist_ok=True)
    open(os.path.join(OUT, 'sixm_host.dll'), 'wb').write(data)
    print(f"host: the pinned one from {source['source_ref']}")


def stage(tag, directory, key):
    """Use a clean output directory and the two artifacts from one reviewed run."""
    windows = Path(directory) / 'windows-packages'
    linux = Path(directory) / 'linux-server'
    out = Path(OUT)
    if not Path(key).is_file():
        fail('Missing release signing key.')
    if Path(ROOT) in Path(key).resolve().parents:
        fail('Keep signing keys outside the checkout.')
    pin = Path(ROOT, 'apps/sixm-launcher/host.sha256').read_text().strip()
    source = json.loads(Path(ROOT, 'apps/sixm-launcher/host-source.json').read_text())
    if source['source_ref'] != tag or sha((windows / 'sixm_host.dll').read_bytes()) != pin:
        fail('Review the helper pin and release tag before signing.')
    out.mkdir(exist_ok=False)
    for name in FILES:
        if name not in ('update.json', 'update.sig'):
            shutil.copyfile(windows / name, out / name)
    server = 'sixm-server-linux-x86_64'
    for name in [server, 'sixm-server-linux-x64.tar.gz', 'mp-framework-pengvin-linux-x64.tar.gz']:
        if name.startswith('mp-framework-') and not (linux / name).exists():
            continue
        shutil.copyfile(linux / name, out / name)
    with tarfile.open(out / 'sixm-server-linux-x64.tar.gz') as archive:
        if archive.extractfile('sixm-server/sixm-server').read() != (out / server).read_bytes():
            fail('Linux package and updater binary differ.')
    build = source_build()
    subprocess.run(['cargo', 'run', '--locked', '--quiet', '-p', 'larp-net', '--example',
                    'sign-update', '--', str(Path(key).resolve()), str(build), out / 'sixm.dll',
                    out, out / 'sixm-server.exe', out / server], cwd=ROOT, check=True,
                   env=dict(os.environ, SIXM_HOST_DLL=str(out / 'sixm_host.dll')), stdout=subprocess.DEVNULL)
    sums = ''.join(f'{sha(f.read_bytes())} *{f.name}\n' for f in sorted(out.iterdir()))
    (out / 'SHA256SUMS.txt').write_text(sums, encoding='ascii')
    check(tag, build, windows)


def check(tag, build, target=TARGET):
    bad = []

    def ok(name, good, why=''):
        print(('ok    ' if good else 'WRONG ') + name + ('' if good else f': {why}'))
        if not good:
            bad.append(name)

    data = {f: open(os.path.join(OUT, f), 'rb').read() for f in FILES if os.path.exists(os.path.join(OUT, f))}
    ok(f'all {len(FILES)} files are there', len(data) == len(FILES), ', '.join(sorted(set(FILES) - set(data))))
    if bad:
        fail('NOT READY')
    built = lambda name: open(os.path.join(target, name), 'rb').read()
    manifest = json.loads(data['update.json'])
    ok('signed as the build in the source', manifest['build'] == int(build) == source_build(), f"{manifest['build']}, {build}, {source_build()}")
    ok('the signature is for this sixm.dll', manifest['sha256'] == sha(data['sixm.dll']), 'sign again')
    run('cargo', 'run', '--locked', '--quiet', '-p', 'larp-net', '--example', 'sign-update', '--', '--verify', OUT)
    ok('the manifest covers the Windows server',
       manifest.get('servers', {}).get('sixm-server.exe') == sha(data['sixm-server.exe']))
    ok('the mod is the one just built', data['sixm.dll'] == built('sixm.dll'))
    ok('the server is the one just built', data['sixm-server.exe'] == built('sixm-server.exe'))
    ok('the menus are inside sixm.dll', built('sixm-nui-host.exe') in data['sixm.dll'], 'build sixm with SIXM_NUI_HOST_EXE')
    pin = open(os.path.join(ROOT, 'apps/sixm-launcher/host.sha256'), encoding='ascii').read().strip()
    ok('the host is the pinned one', sha(data['sixm_host.dll']) == pin)
    ok('the manifest covers this helper', manifest.get('host_sha256') == pin)
    elf = os.path.join(OUT, 'sixm-bridge-ps5.elf')
    if os.path.exists(elf):
        # A PS5 bridge updates itself only to a bridge whose hash the release key signed.
        ok('the manifest covers the PS5 bridge',
           manifest.get('servers', {}).get('sixm-bridge-ps5.elf') == sha(open(elf, 'rb').read()), 'sign with the bridge')
    else:
        print('note  no PS5 bridge in this release (its build failed or was skipped)')
    linux_exe = os.path.join(OUT, 'sixm-server-linux-x86_64')
    if os.path.exists(linux_exe):
        # A Linux host's `restart` updates only to a server whose hash the release key signed.
        ok('the manifest covers the Linux server',
           manifest.get('servers', {}).get('sixm-server-linux-x86_64') == sha(open(linux_exe, 'rb').read()), 'sign with the Linux server')
    else:
        print('note  no Linux server in this release (its build failed or was skipped)')

    def packed(zipname, end):
        z = zipfile.ZipFile(io.BytesIO(data[zipname]))
        return next((z.read(i) for i in z.namelist() if i.endswith(end)), b'')

    ok('mod package holds this sixm.dll', packed('sixm-mod-p11.zip', 'sixm.dll') == data['sixm.dll'])
    ok('mod package holds this host', packed('sixm-mod-p11.zip', 'sixm_host.dll') == data['sixm_host.dll'])
    ok('server package holds this server', packed('sixm-server-p11.zip', 'sixm-server.exe') == data['sixm-server.exe'])
    launcher = zipfile.ZipFile(io.BytesIO(data['SixM-Windows-Launcher.zip']))
    ok('launcher package has the launcher, its .bat and README',
       {'sixm-launcher.exe', 'launcher.bat', 'README.txt'} <= set(launcher.namelist()))
    exe = launcher.read('sixm-launcher.exe') if 'sixm-launcher.exe' in launcher.namelist() else b''
    ok('launcher is the one just built', exe == built('sixm-launcher.exe'))
    ok('launcher carries this host', data['sixm_host.dll'] in exe)
    keys = [f'{f}/{i}' for f in data if f.endswith('.zip') for i in zipfile.ZipFile(io.BytesIO(data[f])).namelist()
            if re.search(r'\.(key|cert|dpapi|log)$|\.env|store\.json$', i)]
    ok('no key, log or saved data packed', not keys, ', '.join(keys))
    sums_path = os.path.join(OUT, 'SHA256SUMS.txt')
    sums = dict(reversed(line.split(' *')) for line in open(sums_path, encoding='ascii').read().splitlines() if ' *' in line) \
        if os.path.exists(sums_path) else {}
    # The PS5 bridge is in the list too when this release has one.
    want = {f: sha(b) for f, b in data.items()}
    if os.path.exists(elf):
        want['sixm-bridge-ps5.elf'] = sha(open(elf, 'rb').read())
    # And the Linux server, when it was built.
    # And the PengVIn mod for Linux players, when it was built.
    for name in ('sixm-server-linux-x64.tar.gz', 'sixm-server-linux-x86_64', 'mp-framework-pengvin-linux-x64.tar.gz'):
        if os.path.exists(os.path.join(OUT, name)):
            want[name] = sha(open(os.path.join(OUT, name), 'rb').read())
    ok('the checksum list is right', sums == want, ', '.join(sorted(set(sums) ^ set(want))) or 'a hash differs')
    if bad:
        fail(f'NOT READY: {len(bad)} wrong')
    print(f'PASS: ready to publish as {tag}')


if __name__ == '__main__':
    what = sys.argv[1] if len(sys.argv) > 1 else ''
    if what == 'plan':
        plan('--server-only' in sys.argv, '--dry-run' in sys.argv)
    elif what == 'stage' and len(sys.argv) == 5:
        stage(*sys.argv[2:])
    elif what == 'host':
        host()
    elif what == 'check' and len(sys.argv) == 4:
        check(sys.argv[2], sys.argv[3])
    else:
        sys.exit(__doc__)
