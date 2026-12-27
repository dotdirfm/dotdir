"""Review pins shared by component tests and release builds."""

import hashlib
import json

EXPECTED = "3444b05348d4a19eb89ddf32df2a290ec974c6c0c1e31106a50a26bd9017d389"


def check_source(guest):
    name = guest.parent.name
    if (
        name == "html"
        and hashlib.sha256((guest / "src/lib.rs").read_bytes()).hexdigest() != EXPECTED
    ):
        raise ValueError("Unexpected upstream HTML guest")
    if name == "dockerfile":
        actual = {
            f.relative_to(guest).as_posix(): hashlib.sha256(f.read_bytes()).hexdigest()
            for f in (guest / "src").rglob("*.rs")
        }
        if actual != json.loads((guest / "sources.json").read_text()):
            raise ValueError("Unexpected upstream Dockerfile guest")
