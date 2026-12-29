#!/usr/bin/env python3
"""Regenerate the journal indexes in this directory.

Pulls bibliographic metadata (title, authors, DOI, volume, issue, article
number, abstract) from the public Crossref REST API and fills abstracts that
Crossref lacks from OpenAlex.

  python3 background/topl/fetch.py toplas [FIRST_VOL [LAST_VOL]]
      ACM TOPLAS, default volumes 42-48 (2020-2026). Writes toplas.json and
      toplas/<year>.md.
  python3 background/topl/fetch.py pacmpl [FIRST_VOL [LAST_VOL]]
      Proceedings of the ACM on Programming Languages (POPL, ICFP, OOPSLA,
      HOPL issues), default volumes 4-10 (2020-2026). Writes
      pacmpl/<year>.json and pacmpl/<year>-<issue>.md.

Standard library only. The unit is the volume, not the calendar date.
"""

import html
import json
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

UA = {"User-Agent": "lamedh-bibliography-fetch"}
HERE = Path(__file__).resolve().parent

JOURNALS = {
    "toplas": {"name": "ACM TOPLAS", "issn": "1558-4593", "base_year": 1978,
               "volumes": (42, 48)},
    "pacmpl": {"name": "PACMPL", "issn": "2475-1421", "base_year": 2016,
               "volumes": (4, 10)},
}


def get_json(url, attempts=6):
    for n in range(attempts):
        try:
            req = urllib.request.Request(url, headers=UA)
            with urllib.request.urlopen(req, timeout=90) as r:
                return json.load(r)
        except (urllib.error.HTTPError, urllib.error.URLError, TimeoutError) as e:
            code = getattr(e, "code", None)
            if (code is not None and code not in (429, 500, 502, 503, 504)) or n == attempts - 1:
                raise
            time.sleep(10 * 2 ** n)


def plain(text):
    """Strip JATS/HTML/MathML markup from a Crossref title or abstract."""
    if not text:
        return ""
    text = re.sub(r"<jats:title>.*?</jats:title>", " ", text, flags=re.S)
    text = re.sub(r"<mml:annotation[^>]*>.*?</mml:annotation>", "", text, flags=re.S)
    text = re.sub(r"</jats:p>\s*<jats:p>", "\n\n", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = html.unescape(text)
    # Some abstracts carry HTML escaped inside the JATS; strip it after unescaping.
    text = re.sub(r"</?(?:tt|a|em|i|b|sup|sub|code|br|p|span|strong)\b[^>]*>", "", text)
    paras = [" ".join(p.split()) for p in text.split("\n\n")]
    return "\n\n".join(p for p in paras if p)


def openalex_abstract(inv):
    if not inv:
        return ""
    words = sorted((i, w) for w, idx in inv.items() for i in idx)
    return " ".join(w for _, w in words)


def crossref_items(issn, lo_year, hi_year):
    items, cursor = [], "*"
    while True:
        q = urllib.parse.urlencode({
            "filter": f"from-pub-date:{lo_year - 1}-06-01,until-pub-date:{hi_year}-12-31",
            "rows": 1000,
            "cursor": cursor,
            "select": "DOI,title,abstract,author,issued,volume,issue,article-number",
        })
        msg = get_json(f"https://api.crossref.org/journals/{issn}/works?{q}")["message"]
        items += msg["items"]
        if not msg["items"]:
            return items
        cursor = msg["next-cursor"]


def fill_from_openalex(records):
    missing = [r for r in records if not r["abstract"]]
    for i in range(0, len(missing), 40):
        chunk = missing[i:i + 40]
        q = urllib.parse.urlencode({
            "filter": "doi:" + "|".join(r["doi"] for r in chunk),
            "per-page": 50,
            "select": "doi,abstract_inverted_index",
        })
        found = {}
        for w in get_json(f"https://api.openalex.org/works?{q}")["results"]:
            if w.get("doi"):
                found[w["doi"].lower().replace("https://doi.org/", "")] = w
        for r in chunk:
            a = openalex_abstract((found.get(r["doi"]) or {}).get("abstract_inverted_index"))
            if a:
                r["abstract"], r["abstract_source"] = a, "openalex"


def collect(journal, first, last):
    cfg = JOURNALS[journal]
    base = cfg["base_year"]
    lo, hi = base + first, base + last
    items = crossref_items(cfg["issn"], lo, hi)

    def volume(x):
        if x.get("volume") and str(x["volume"]).isdigit():
            return int(x["volume"])
        return x["issued"]["date-parts"][0][0] - base  # online first: by year

    records, seen = [], set()
    for x in items:
        v = volume(x)
        doi = x["DOI"].lower()
        if not first <= v <= last or doi in seen:
            continue
        seen.add(doi)
        abstract = plain(x.get("abstract"))
        records.append({
            "doi": doi,
            "title": plain(x["title"][0]) if x.get("title") else "",
            "authors": [" ".join(p for p in (a.get("given"), a.get("family")) if p)
                        or a.get("name", "") for a in x.get("author", [])],
            "volume": v,
            "year": base + v,
            "issue": str(x["issue"]) if x.get("issue") else None,
            "article": x.get("article-number"),
            "issued": "-".join(f"{p:02d}" for p in x["issued"]["date-parts"][0]),
            "abstract": abstract,
            "abstract_source": "crossref" if abstract else "",
        })
    fill_from_openalex(records)

    def key(r):
        art = str(r["article"] or "")
        num = int(art) if art.isdigit() else 10**6
        iss = r["issue"]
        rank = (0, int(iss), "") if iss and iss.isdigit() else (1, 0, iss) if iss else (2, 0, "")
        return (r["volume"], rank, num, r["issued"], r["doi"])

    records.sort(key=key)
    return records


def entry(r):
    meta = [", ".join(r["authors"]) or "(no authors listed)",
            f"[doi:{r['doi']}](https://doi.org/{r['doi']})"]
    if r["article"]:
        meta.append(f"article {r['article']}")
    meta.append(r["issued"])
    return [f"### {r['title']}", "", " · ".join(meta), "",
            r["abstract"] or "_No abstract in Crossref or OpenAlex._", ""]


def write_toplas(records, first, last):
    (HERE / "toplas.json").write_text(json.dumps(records, indent=1, ensure_ascii=False) + "\n")
    out = HERE / "toplas"
    out.mkdir(exist_ok=True)
    for v in range(first, last + 1):
        rs = [r for r in records if r["volume"] == v]
        if not rs:
            continue
        year = rs[0]["year"]
        lines = [f"# TOPLAS volume {v} ({year})", "",
                 f"{len(rs)} items. Generated by `fetch.py`; do not edit by hand.", ""]
        cur = object()
        for r in rs:
            if r["issue"] != cur:
                cur = r["issue"]
                lines += [f"## Issue {cur}" if cur else "## Online first (no issue assigned yet)", ""]
            lines += entry(r)
        (out / f"{year}.md").write_text("\n".join(lines))


def write_pacmpl(records, first, last):
    out = HERE / "pacmpl"
    out.mkdir(exist_ok=True)
    for v in range(first, last + 1):
        rs = [r for r in records if r["volume"] == v]
        if not rs:
            continue
        year = rs[0]["year"]
        (out / f"{year}.json").write_text(json.dumps(rs, indent=1, ensure_ascii=False) + "\n")
        for iss in sorted({r["issue"] or "none" for r in rs}):
            group = [r for r in rs if (r["issue"] or "none") == iss]
            lines = [f"# PACMPL volume {v} ({year}), issue {iss}", "",
                     f"{len(group)} papers. Generated by `fetch.py`; do not edit by hand.", ""]
            for r in group:
                lines += entry(r)
            (out / f"{year}-{iss}.md").write_text("\n".join(lines))


def main():
    journal = sys.argv[1] if len(sys.argv) > 1 else "toplas"
    if journal not in JOURNALS:
        sys.exit(f"unknown journal {journal!r}; choose from {', '.join(JOURNALS)}")
    first, last = JOURNALS[journal]["volumes"]
    if len(sys.argv) > 2:
        first = int(sys.argv[2])
    if len(sys.argv) > 3:
        last = int(sys.argv[3])
    records = collect(journal, first, last)
    {"toplas": write_toplas, "pacmpl": write_pacmpl}[journal](records, first, last)
    n_abs = sum(1 for r in records if r["abstract"])
    print(f"{journal}: {len(records)} records, {n_abs} with abstracts, volumes {first}-{last}")


if __name__ == "__main__":
    main()
