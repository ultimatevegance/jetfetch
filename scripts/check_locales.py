"""Check embedded UI translations without needing a graphics toolchain."""
import json
import re
from pathlib import Path

root = Path(__file__).resolve().parents[1]
keys = set()


def no_duplicates(pairs):
    result = dict(pairs)
    assert len(result) == len(pairs), "Repeated translation key"
    return result


for locale in ("en", "zh-CN", "zh-TW"):
    path = root / "locales" / f"{locale}.json"
    catalog = json.loads(path.read_text(encoding="utf-8"), object_pairs_hook=no_duplicates)
    if not keys:
        keys = set(catalog)
    assert keys == set(catalog), (locale, keys.symmetric_difference(catalog))
    assert all(isinstance(v, str) and v.strip() for v in catalog.values()), locale

for path in (root / "src").rglob("*.rs"):
    source = path.read_text(encoding="utf-8")
    missing = set(re.findall(r'\bt\("([a-z_]+)"\)', source)) - keys
    assert not missing, (path, missing)
    if path.name != "tests.rs":
        assert not re.search(r"[\u3400-\u9fff]", source), f"Use a language pack in {path}"
print(f"Verified {len(keys)} entries in each of 3 catalogs")
