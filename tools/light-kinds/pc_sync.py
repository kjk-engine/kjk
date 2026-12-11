"""Glue for pc-bake.sh: works out which files of a Mac folder the PC's copy lacks.

  pc_sync.py plan <folder> <old manifest> <work>
    Lists every file of <folder> that a bake reads, with its size and time,
    into <work>/manifest. Files that are new or changed since <old manifest>
    go into <work>/changed, with their sizes in <work>/changed-sizes, and
    files that are gone go into <work>/deleted. Folders to make empty go
    into <work>/dirs. In a game's folder it skips
    the movies, music, voices, sounds and lip files, which a bake never reads.
  pc_sync.py split <folder> <work>
    Reads <work>/seed-hashes, the PC's hashes of files of the PC's own install
    with the same path and size, and hashes the same files here. Files that
    match go into <work>/from-seed, to be copied on the PC itself. The rest go
    into <work>/send, to be sent over the network.
"""
import hashlib
import os
import sys

SKIPPED_FOLDERS = {'movies', 'streammusic', 'streamsounds', 'streamvoice', 'lips'}
SKIPPED_NAMES = {'.ds_store', '.pc-bake-manifest'}


def walk(folder):
    is_game = os.path.isfile(os.path.join(folder, 'chitin.key'))
    found = {}
    for here, dirs, files in os.walk(folder):
        rel_here = os.path.relpath(here, folder)
        if rel_here == '.' and is_game:
            # kjk tells KOTOR 2 from KOTOR 1 by its StreamVoice folder, so
            # each skipped folder is still made on the PC, empty.
            found.update({d + '/': (0, 0) for d in dirs if d.lower() in SKIPPED_FOLDERS})
            dirs[:] = [d for d in dirs if d.lower() not in SKIPPED_FOLDERS]
        for name in files:
            if name.lower() in SKIPPED_NAMES:
                continue
            path = os.path.join(here, name)
            rel = os.path.normpath(os.path.join(rel_here, name)).replace(os.sep, '/')
            info = os.stat(path)
            found[rel] = (info.st_size, info.st_mtime_ns)
    return found


def read_manifest(path):
    known = {}
    if os.path.isfile(path):
        for line in open(path, encoding='utf-8'):
            rel, size, mtime = line.rstrip('\n').split('\t')
            known[rel] = (int(size), int(mtime))
    return known


def write_lines(path, lines):
    with open(path, 'w', encoding='utf-8', newline='\n') as out:
        for line in lines:
            out.write(line + '\n')


def plan(folder, old, work):
    now = walk(folder)
    before = read_manifest(old)
    changed = sorted(rel for rel, entry in now.items() if before.get(rel) != entry)
    deleted = sorted(rel for rel in before if rel not in now)
    write_lines(os.path.join(work, 'manifest'), (f'{rel}\t{s}\t{m}' for rel, (s, m) in sorted(now.items())))
    write_lines(os.path.join(work, 'dirs'), (rel for rel in changed if rel.endswith('/')))
    changed = [rel for rel in changed if not rel.endswith('/')]
    write_lines(os.path.join(work, 'changed'), changed)
    write_lines(os.path.join(work, 'changed-sizes'), (f'{now[rel][0]}\t{rel}' for rel in changed))
    write_lines(os.path.join(work, 'deleted'), (rel for rel in deleted if not rel.endswith('/')))
    size = sum(now[rel][0] for rel in changed)
    now = {rel: entry for rel, entry in now.items() if not rel.endswith('/')}
    print(f'{len(now)} files a bake reads, {len(changed)} new or changed ({size / 1e6:.1f} MB), {len(deleted)} gone')


def sha256(path):
    digest = hashlib.sha256()
    with open(path, 'rb') as source:
        while chunk := source.read(1 << 22):
            digest.update(chunk)
    return digest.hexdigest()


def split(folder, work):
    changed = [line.rstrip('\n') for line in open(os.path.join(work, 'changed'), encoding='utf-8') if line.strip()]
    seed = {}
    hashes = os.path.join(work, 'seed-hashes')
    if os.path.isfile(hashes):
        for line in open(hashes, encoding='utf-8'):
            digest, rel = line.rstrip('\n').split('\t', 1)
            seed[rel] = digest
    from_seed = [rel for rel in changed if rel in seed and sha256(os.path.join(folder, rel)) == seed[rel]]
    taken = set(from_seed)
    send = [rel for rel in changed if rel not in taken]
    write_lines(os.path.join(work, 'from-seed'), from_seed)
    write_lines(os.path.join(work, 'send'), send)
    size = sum(os.path.getsize(os.path.join(folder, rel)) for rel in send)
    print(f'{len(from_seed)} files are copied from the PC\'s own install, {len(send)} are sent ({size / 1e6:.1f} MB before compression)')


if __name__ == '__main__':
    if len(sys.argv) == 5 and sys.argv[1] == 'plan':
        plan(sys.argv[2], sys.argv[3], sys.argv[4])
    elif len(sys.argv) == 4 and sys.argv[1] == 'split':
        split(sys.argv[2], sys.argv[3])
    else:
        print(__doc__)
        sys.exit(2)
