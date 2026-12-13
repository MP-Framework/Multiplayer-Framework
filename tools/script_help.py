"""Look up script documentation locally, with editor-friendly path:line results."""
import argparse
import check_docs


def matches(query):
    reference = "docs/modding/reference.md"
    if check_docs.rows(reference, "Function") != check_docs.api_functions():
        raise SystemExit("Script inventory changed; run python tools/check_docs.py")
    needle = query.casefold()
    for path in (reference, "docs/modding/recipes.md", "docs/modding/offline.md"):
        for number, line in enumerate(check_docs.read(path).splitlines(), 1):
            if needle in line.casefold():
                yield f"{path}:{number}: {line.strip()}"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("query", type=str.strip)
    args = parser.parse_args()
    if not args.query:
        parser.error("enter a word or function name")
    results = list(matches(args.query))
    if not results:
        raise SystemExit("No match in local script help")
    print(*results, sep=chr(10))
