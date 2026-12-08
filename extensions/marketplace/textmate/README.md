# TextMate Languages

Install this universal, data-only extension for syntax highlighting. Individual
extension grammars can override these defaults. Language servers are independent.

Build with `python3 scripts/package-textmate.py --out dist`. The build takes the
grammar catalog and provenance from the irosashi version in Cargo.lock. It does
not include its themes. See provenance.lock.json for upstream revisions.
