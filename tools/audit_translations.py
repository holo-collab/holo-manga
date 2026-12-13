"""Find possible untranslated app text. Run from a Git checkout with Python 3.10+.

This is a review aid. A literal can be translated later, used as a protocol
identifier, or come from a technical error. Never import the results as keys.
"""
import argparse
import bisect
from collections import Counter
import html
import json
from pathlib import Path
import re
import subprocess

ROOT = Path(__file__).resolve().parents[1]
# Skip comments without eating URLs or quoted text. Keep braces to bound Rust
# test items, including inline test modules followed by production code.
TOKEN = re.compile(r'''(?P<skip>//[^\n]*|/\*.*?\*/|'(?:\\.|[^'\\\n])')'''
                   r'''|(?P<test>\#\[\s*(?:cfg\(\s*(?:test\s*|all\(test,[^\]]*\))\)|test)\s*\])'''
                   r'''|(?P<brace>[{};])|(?P<raw>r(?P<hash>\#{1,8})".*?"(?P=hash)|""".*?""")'''
                   r'''|(?P<text>"(?:\\.|[^"\\])*")''', re.S)
DIRECT = re.compile(r'(?:\.text(?:_\w+)?|draw_\w+|setContent(?:Title|Text)|setMessage|setTitle|'
                    r'NotificationChannel|Notification\.Action\.Builder|Toast\.makeText|\w*[Tt]oast|'
                    r'setPositiveButton|setNegativeButton|setHint|setLabel|show_message|'
                    r'bg::post(?:_quiet)?|setWindowTitle|set_title)\s*\(')
LOOKUP = re.compile(r'(?:\b(?:tr|uiText)\s*\(\s*|messages\[\s*@|messages\[@".*?"\]\s*\?:\s*@)$')
DIAGNOSTIC = re.compile(r'\b(?:log::\w+!|Log\.\w+|(?:debug_)?assert\w*!|e?println!|panic!|'
                        r'expect|starts_with|ends_with|contains|env!|include_\w+!)\s*\(')
DYNAMIC = re.compile(r'\{[^{}]*\}|\$\w+|%[sdif@u]|%\d+\$\w')
WORDS = re.compile(r'[a-zA-Z]{2,}')
EXTENSIONS = {'.rs', '.kt', '.java', '.m', '.mm', '.c', '.h', '.swift', '.xml', '.plist', '.strings', '.html'}
PACKAGING = {'bundle-ios.sh', 'bundle-desktop.sh', 'package-flatpak.sh', 'package-linux.sh'}


def sources():
    files = subprocess.check_output(['git', 'ls-files', '-z'], cwd=ROOT).decode().split('\0')
    for name in files:
        path = Path(name)
        if path.name in PACKAGING:
            yield path
        elif (path.suffix in EXTENSIONS and path.parts[0] in ('android', 'crates', 'ios', 'desktop')
              and not {'tests', 'test', 'examples', 'androidTest', 'wasm3', 'benches'}.intersection(path.parts)
              and not re.search(r'(?:^|_)tests?$', path.stem) and path.name not in {'build.rs', 'testing.rs', 'testserve.rs'}):
            yield path


# A Kotlin string template may contain quoted branches, for example
# "Checking for new ${if (anime) "episodes" else "chapters"}".
KOTLIN_TOKEN = re.compile(TOKEN.pattern.replace(r'[^"\\]', r'\$\{[^{}]*\}|[^"\\$]|\$(?!\{)'), re.S)


def literals(source, suffix):
    depth = 0
    lexer = KOTLIN_TOKEN if suffix == '.kt' else TOKEN
    for token in lexer.finditer(source):
        if suffix == '.rs' and token['test'] and not depth:
            depth = 1
        elif depth:
            if token['brace'] == '{':
                depth += 1
            elif token['brace'] == '}':
                depth -= 1
                if depth == 1:
                    depth = 0
            elif token['brace'] == ';' and depth == 1:
                depth = 0
        elif token['text'] or token['raw']:
            raw = token[0]
            yield token.start(), raw[raw.index('"') + (3 if raw.startswith('"""') else 1):
                                     raw.rindex('"') - (2 if raw.startswith('"""') else 0)]


def candidates(path, source, catalog):
    lines = [m.start() for m in re.finditer('\n', source)]
    if path.suffix == '.html':
        # Only app-owned navigation and headings, never license bodies.
        values = [(m.start(), html.unescape(m[1])) for m in re.finditer(
            r"<(?:title|h1|h2|p class='lead')>([^<]+)<", source)]
        values += [(m.start(), m[1]) for m in re.finditer(r"placeholder='([^']+)'", source)]
    elif path.suffix in ('.sh', '.plist', '.xml'):
        patterns = [
            r'<key>NS\w+UsageDescription</key>\s*<string>([^<]+)</string>',
            r'<string [^>]*name="[^"]+"[^>]*>([^<]+)</string>',
            r'android:(?:label|hint|text|contentDescription)="([^"]+)"',
            r"""(?m)^summary=["']([^"']+)["']""",
        ]
        values = [(m.start(), m[1]) for pattern in patterns for m in re.finditer(pattern, source)]
    else:
        values = literals(source, path.suffix)
    for pos, value in values:
        before = source[max(0, pos-400):pos]
        line = before.rsplit('\n', 1)[-1]
        if value.startswith(('http:', 'https:', '@', '/', 'www.')):
            continue
        lookup = LOOKUP.search(before)
        if lookup and value in catalog:
            continue
        text = value.strip()
        if text in {'Holo Manga', 'DEPRECATION', 'UTF-8', 'GET', 'POST', 'HEAD', 'Content-Type'}:
            continue
        if re.match(r'(?i)(?:SELECT .+ FROM |INSERT (?:OR \w+ )?INTO |UPDATE \w+ SET |'
                    r'(?:CREATE|ALTER|DROP) (?:UNIQUE )?(?:TABLE|INDEX) |DELETE FROM |PRAGMA )', text):
            continue
        display = DIRECT.search(line) or re.search(r'\b(?:text|hint)\s*=\s*$', line)
        if 'Notifier' in path.stem or path.name == 'bg.rs':
            display = True
        words = WORDS.findall(DYNAMIC.sub(' ', text))
        if not words or len(text) > 500 or re.search(r'<(?:html|div|script|body)|\b\w+://', text, re.I):
            continue
        if len(words) == 1 and not (lookup or display or DYNAMIC.search(text) or value in catalog or
                                    re.fullmatch(r'[A-Z][A-Za-z]+[.!?…:]*', text)):
            continue
        if len(words) > 1 and not re.search(r'\s', text) and not DYNAMIC.search(text):
            continue
        if re.search(r'(?:^|\s)(?:use|import|package)\s|^\s*#(?:include|import)', line):
            continue
        if DIAGNOSTIC.search(line):
            continue
        area = path.parts[1] if path.parts[0] == 'crates' else path.parts[0]
        if area == 'tools':
            area = 'Packaging'
        if lookup:
            review = 'Lookup absent from catalog'
        elif display or area == 'Packaging' or path.suffix in ('.html', '.xml'):
            review = 'Display calls and notifications'
        elif area == 'ui' or path.stem.startswith(('ui', 'big_')) or re.search(
                r'\b(?:title|label|message|description|hint|subtitle|body|prompt|error|desc)\s*[:=]', line):
            review = 'Interface and labels'
        else:
            review = 'Other strings and errors'
        yield (review, area, 'In catalog' if value in catalog else 'Absent',
               'Formatted' if DYNAMIC.search(value) else 'Literal',
               str(path), bisect.bisect_left(lines, pos) + 1, value)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, default=ROOT / 'target/translation-audit')
    args = parser.parse_args()
    catalog = json.loads((ROOT / 'translations/en.json').read_text(encoding='utf8'))
    paths = list(sources())
    rows = sorted(row for path in paths for row in candidates(
        path, (ROOT / path).read_text(encoding='utf8'), catalog))
    args.out.mkdir(parents=True, exist_ok=True)
    data = [dict(zip(('review', 'area', 'catalog', 'form', 'file', 'line', 'text'), r)) for r in rows]
    (args.out / 'candidates.json').write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding='utf8')
    print(f"Open {args.out / 'index.html'}")
    print(f'{len(paths)} files scanned, {len(rows)} candidates, {len(set(r[-1] for r in rows))} distinct strings')
    for key in range(4):
        print(Counter(r[key] for r in rows))
    report = render(rows, len(paths))
    (args.out / 'index.html').write_text(report, encoding='utf8')


def render(rows, count):
    head = f"""<!doctype html><meta charset="utf-8"><title>Holo Manga translation audit</title>
<style>body{{font:15px system-ui;color:#163040;margin:24px}}table{{border-collapse:collapse;width:100%}}
th,td{{padding:8px;text-align:left;border-bottom:1px solid #ddd;overflow-wrap:anywhere}}
thead,header{{background:white}}header{{position:sticky;top:0;padding:8px 0}}
input,select{{padding:8px;margin:2px}}tr:nth-child(even){{background:#eef6fa}}
td:last-child{{width:33%;white-space:pre-wrap}}td:nth-child(5){{font:13px monospace}}</style>
<h1>Holo Manga translation audit</h1><p>Scanned {count} production source and packaging files.
Each row is a review candidate. Some literals are translated downstream or serve as technical identifiers.
Catalog membership alone cannot establish what appears on screen.</p>
<header><input type="search" placeholder="Search text or path" aria-label="Search">"""
    for i, name in enumerate(('Review group', 'Area', 'English catalog', 'Form')):
        head += '<select aria-label="' + name + '"><option value="">' + name + '</option>'
        head += ''.join('<option>' + html.escape(v) + '</option>' for v in sorted({r[i] for r in rows})) + '</select>'
    head += ' <output></output></header><table><thead><tr><th>Review group<th>Area<th>Catalog<th>Form<th>Source<th>Text</thead><tbody>'
    body = ''.join('<tr>' + ''.join('<td>' + html.escape(v) + '</td>' for v in
                   (*r[:4], f'{r[4]}:{r[5]}', r[6])) + '</tr>' for r in rows)
    return head + body + """</tbody></table><script>
const filters = [...document.querySelectorAll('select')];
const rows = [...document.querySelectorAll('tbody tr')];
function update() {
  const query = document.querySelector('input').value.toLowerCase();
  let total = 0;
  for (const row of rows) {
    row.hidden = filters.some((f,i) => f.value && row.cells[i].textContent !== f.value)
      || !row.textContent.toLowerCase().includes(query);
    if (!row.hidden) total++;
  }
  document.querySelector('output').textContent = total + ' of ' + rows.length + ' candidates';
}
document.addEventListener('input', update);
update();
</script>"""


if __name__ == '__main__':
    main()
