# Part of tools/scrub/scan.sh (ADR 0027): every blob once, its paths, personal data, big blobs and images. Read only.
import collections, re, subprocess, sys
out = sys.argv[1]
paths = collections.defaultdict(set)
for line in sys.stdin:
    sha, _, path = line.rstrip("\n").partition(" ")
    if path:
        paths[sha].add(path)
head = set(subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.split("\n"))
idents = set(re.findall(r"<([^>]+)>", open(out + "/identities.txt").read()))
pats = {
    "personal-path": re.compile(rb"(?:/Users/(?!runner\b|Shared\b|you\b|me\b|name\b|<)[A-Za-z0-9._-]+|/home/(?!runner\b|user\b|you\b|me\b|builder\b|<)[A-Za-z0-9._-]+|[A-Z]:\\\\Users\\\\[A-Za-z0-9._-]+)"),
    "local-host": re.compile(rb"\b[A-Za-z0-9-]+(?:-MacBook[A-Za-z0-9-]*|\.local|\.lan|\.home\.arpa)\b"),
    # every host a test names, for a reader to check that none is a real gallery site (ADR 0011: example.org names)
    "test-host": re.compile(rb"https?://([a-z0-9.-]+\.[a-z]{2,})"),
    "email": re.compile(rb"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}\b"),
}
# public lists that are full of other people's addresses by design: the public suffix list, the licence texts
email_skip = re.compile(r"(?:psl\.dat|third-party\.txt|THIRD-PARTY-NOTICES\.md)$")
email_ok = re.compile(r"(?:@example\.(?:org|com|net)|@users\.noreply\.github\.com|@anthropic\.com|^git@|@localhost)$")
reserved = re.compile(r"(?:^|\.)(?:example(?:\.(?:org|com|net|co\.uk))?|localhost|invalid|test)$")
img = re.compile(r"\.(?:png|jpe?g|gif|webp|avif|jxl|bmp|tiff?|ico|icns|svg|heic)$", re.I)
cat = subprocess.Popen(["git", "cat-file", "--batch"], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
found = collections.defaultdict(set)
big, images = [], []
for sha, ps in paths.items():
    cat.stdin.write(sha.encode() + b"\n"); cat.stdin.flush()
    hdr = cat.stdout.readline().split()
    if hdr[1] != b"blob":
        cat.stdout.read(int(hdr[2]) + 1); continue
    size = int(hdr[2]); data = cat.stdout.read(size + 1)[:-1]
    inhead = "yes" if ps & head else "no"
    if size > 1 << 20:
        big.append((size, sha, inhead, ";".join(sorted(ps))))
    if any(img.search(p) for p in ps):
        images.append((sha, size, inhead, ";".join(sorted(ps))))
    if b"\0" in data[:8000]:
        continue
    for kind, rx in pats.items():
        for m in set(rx.findall(data)):
            v = m.decode("utf-8", "replace")
            if kind == "email" and (v in idents or email_ok.search(v) or img.search(v)
                                    or all(email_skip.search(p) for p in ps)):
                continue
            if kind == "test-host" and (not any("/tests/" in p or "fake-site" in p for p in ps)
                                        or reserved.search(v)):
                continue
            if kind == "local-host" and v == "mise.local":  # mise.local.toml, a file name
                continue
            found[(kind, v)].update(ps)
with open(out + "/blobs.tsv", "w") as f:
    for (kind, v), ps in sorted(found.items()):
        live = subprocess.run(["git", "grep", "-qF", v, "HEAD", "--"], capture_output=True).returncode == 0
        inhead = "yes" if live else "no"
        f.write(f"{kind}\t{v}\tin-head:{inhead}\t{';'.join(sorted(ps))}\n")
with open(out + "/big.tsv", "w") as f:
    for row in sorted(big, reverse=True):
        f.write("\t".join(map(str, row)) + "\n")
with open(out + "/images.tsv", "w") as f:
    for row in sorted(images, key=lambda r: r[3]):
        f.write("\t".join(map(str, row)) + "\n")
