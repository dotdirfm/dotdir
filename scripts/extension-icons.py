"""Rebuild marketplace PNG assets using rsvg-convert. Coordinates use a 32-unit grid."""
from pathlib import Path
import subprocess
import sys

# Keep the orange DotDir dot separate from the pictogram at small sizes.
glyphs = {
    "material-icons": "M5 10 16 4 27 10 16 16Z M5 15 16 21 27 15 M5 20 16 26 21 23",
    "json-language": "M11 5H9q-2 0-2 3v3q0 3-3 3 3 0 3 3v2q0 3 2 3h2 M19 5h2q2 0 2 3v3q0 3 3 3-3 0-3 3v2q0 3-2 3h-2 M14 11h2 M14 17h2",
    "json": "M11 5H9q-2 0-2 3v3q0 3-3 3 3 0 3 3v2q0 3 2 3h2 M19 5h2q2 0 2 3v3q0 3 3 3-3 0-3 3v2q0 3-2 3h-2 M14 11h2 M14 17h2 M14 22l2-2",
    "yaml": "M7 6h8l5 5-6 6-6-6 M14 11l4 4 5-5v11H7",
    "toml": "M7 6h18v4H7z M7 13h11v4H7z M7 20h14v4H7z",
    "zip": "M6 4h15l4 4v14H6z M14 4v2h3v2h-3v2h3v2h-3v2 M13 15h5v4h-5z",
    "sevenz": "M6 4h15l4 4v14H6z M11 9h9l-6 9",
    "tar": "M5 5h20v5H5z M7 10v12h16V10 M12 14h6",
    "iso": "M23 20a10 10 0 1 0-3 3 M18 14a3 3 0 1 1-6 0 3 3 0 1 1 6 0 M18 8l2-3 M9 20l2-2",
    "dmg": "M6 16l3-10h12l3 10v5H6z M6 16h18 M19 18.5h1",
    "git": "M9 10v8 M9 16c0-5 12-1 12-8 M9 4a3 3 0 1 0 .01 0 M9 18a3 3 0 1 0 .01 0 M21 3a3 3 0 1 0 .01 0",
    "svn": "M6 6h17M6 13h17M6 20h17 M10 4v4 M18 11v4 M13 18v4",
    "processes": "M4 15h5l4-9 4 15 3-10 2 4h4",
    "remote": "M4 5h13v10H4z M10 15v4h-3 6 M20 11h5v9h-8v-2",
    "sqlite": "M6 8a9 4 0 1 0 18 0 9 4 0 1 0-18 0 M6 8v12q3 5 15 2 M24 8v10 M6 14q9 7 18 0",
    "pdf": "M7 4h10l6 6v12H7z M17 4v6h6 M10 18l7-7-2 8-3-5 8 3",
    "font": "M5 22l7-17 7 17 M8 16h8 M19 15q6-3 6 2v4 M25 17q-7-1-5 4 2 2 5-1",
    "typescript": "M4 7h10 M9 7v14 M25 8q-8-4-8 2c0 4 8 3 8 7q0 6-9 3",
    "astro": "M5 20l7-15h6l6 15 M12 15l3-8 3 8 M11 19q4 4 8 0l-4 6z",
    "vue": "M4 6h6l5 8 5-8h6L15 23z",
    "svelte": "M23 9q-1-7-8-3l-6 4q-5 5 1 8 M7 18q2 8 9 4l6-4q5-6-2-9 M11 16l8-5",
    "tree-sitter": "M6 4v17h5 M6 10h7 M13 7h9v6h-9z M12 18h8v6h-8z",
    "textmate": "M5 6h19 M5 11h12 M9 16h15 M5 21h10",
    "rust": "M16 11a5 5 0 1 0 .01 0 M16 4v3 M16 25v3 M4 16h3 M25 16h3 M7.5 7.5l2 2 M22.5 22.5l2 2 M24.5 7.5l-2 2 M9.5 22.5l-2 2",
}
root = Path(__file__).resolve().parents[1] / "extensions/marketplace"
for name in sys.argv[1:] or glyphs:
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32" width="128" height="128">
    <rect width="32" height="32" rx="6" fill="#121e30"/>
    <path d="{glyphs[name]}" fill="none" stroke="#baddfa" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/>
    <circle cx="25" cy="25" r="3" fill="#f3a51c" stroke="#121e30" stroke-width="1.5"/>
    </svg>'''
    subprocess.run(["rsvg-convert", "-o", root / name / "icon.png"], input=svg.encode(), check=True)
