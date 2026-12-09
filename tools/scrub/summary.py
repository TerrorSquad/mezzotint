# Part of tools/scrub/scan.sh (ADR 0027): the counts per category, never the values. Read only.
import collections, json, sys
out = sys.argv[1]
leaks = json.load(open(out + "/gitleaks.json"))
by = collections.Counter(x["RuleID"] for x in leaks)
blobs = [l.split("\t") for l in open(out + "/blobs.tsv")]
kinds = collections.Counter((b[0], b[2]) for b in blobs)
big = [l.split("\t") for l in open(out + "/big.tsv")]
imgs = [l.split("\t") for l in open(out + "/images.tsv")]
with open(out + "/summary.txt", "w") as f:
    f.write(f"secrets (gitleaks, after allow.toml): {len(leaks)}\n")
    for k, v in sorted(by.items()): f.write(f"  {k}: {v}\n")
    f.write("personal data in blobs (distinct values):\n")
    for (k, h), v in sorted(kinds.items()): f.write(f"  {k} ({h}): {v}\n")
    nb = sum(1 for b in big if b[2] == "yes")
    f.write(f"blobs over 1 MiB: {len(big)} ({nb} in HEAD)\n")
    ni = sum(1 for i in imgs if i[2] == "yes")
    f.write(f"image blobs: {len(imgs)} ({ni} in HEAD)\n")
    f.write(open(out + "/trailers.txt").read())
    f.write("identities:\n" + open(out + "/identities.txt").read())
print(open(out + "/summary.txt").read())
