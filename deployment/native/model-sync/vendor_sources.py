"""First-party text tariffs. No user input in URLs, no provider credentials, no JS evaluation."""

import concurrent.futures
import datetime as dt
from fractions import Fraction
from html.parser import HTMLParser
import json
import re
import urllib.request

from catalog import require
from provider import NoRedirect

URLS = {
    "openai": "https://developers.openai.com/api/docs/pricing.md",
    "snapshot": "https://developers.openai.com/api/docs/models/gpt-5.4",
    "anthropic": "https://platform.claude.com/docs/en/about-claude/pricing.md",
    "google": "https://aistudio.google.com/docs/pricing?hl=en",
    "redirects": "https://aistudio.google.com/docs/deprecations",
    "grok": "https://docs.grok.com/developers/models",
    "deepseek": "https://api-docs.deepseek.com/quick_start/pricing/",
    "kimi": "https://platform.kimi.ai/docs/pricing/chat",
    "minimax": "https://platform.minimax.io/docs/pricing/overview.md",
    "zai": "https://docs.z.ai/guides/overview/pricing.md",
    "qwen": "https://www.alibabacloud.com/help/en/model-studio/model-pricing",
    "qwen_cache": "https://www.alibabacloud.com/help/en/model-studio/qwen3-8-max",
}
TEXT = ("input", "output", "cache_read")
GPT = (*TEXT, "cache_write", "cache_write_12h")
CLAUDE = ("input", "cache_write", "cache_write_1h", "cache_read", "output")


def fetch(name):
    want = "text/html" if name in ("kimi", "qwen", "qwen_cache", "deepseek") else "text/markdown"
    req = urllib.request.Request(
        URLS[name],
        headers={
            "Accept": want,
            "Accept-Language": "en",
            "User-Agent": "LMM-ModelCatalog/1.0",
        },
    )
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect())
    try:
        with opener.open(req, timeout=12) as response:
            require(response.status == 200 and response.geturl() == URLS[name], "redirect")
            content = response.read(2_000_001)
            require(len(content) <= 2_000_000, "oversize")
            return content.decode("utf-8")
    except Exception:
        return ""


def compact(line):
    return " ".join(line.split())


class Tables(HTMLParser):
    def __init__(self, doc):
        super().__init__()
        self.tables = []
        self.cell = None
        self.feed(doc)
        self.close()

    def handle_starttag(self, tag, attrs):
        if tag == "table":
            self.tables.append([])
        if tag == "tr" and self.tables:
            self.tables[-1].append([])
        if tag in ("th", "td"):
            self.cell = []

    def handle_data(self, data):
        if self.cell is not None:
            self.cell.append(data)

    def handle_endtag(self, tag):
        if tag in ("td", "th") and self.cell is not None and self.tables and self.tables[-1]:
            self.tables[-1][-1].append(compact(" ".join(self.cell)))
            self.cell = None


def money(cell):
    cell = re.sub(r"<sup>[0-9]+</sup>$", "", cell.strip()).replace("\\$", "$")
    m = re.fullmatch(r"\$([0-9]{1,4}(?:\.[0-9]{1,6})?)(?: / MTok)?", cell)
    require(m, "invalid_currency_or_scale")
    value = Fraction(m[1]) * 1_000_000
    require(0 < value <= 1_000_000_000 and value.denominator == 1, "invalid_tariff")
    return int(value)


def markdown(body, header):
    require(body.count(header) == 1, "missing_or_ambiguous_header")
    lines = body.split(header)[1].strip().splitlines()
    require(lines and re.fullmatch(r"[| \t:\-]+", lines[0]), "table_header")
    cols = header.count("|") - 1
    for line in lines[1:]:
        if not line.startswith("|"):
            break
        fields = [v.strip() for v in line.strip().strip("|").split("|")]
        require(len(fields) == cols, "column_change")
        yield fields


def rates(keys, cells):
    require(len(keys) == len(cells), "meter_count")
    return dict(zip(keys, map(money, cells)))


def row(mid, first, cap=None, second=None, **extra):
    tiers = [[None, first]]
    if cap is not None:
        require(
            second and first.keys() == second.keys() and 0 < cap < 100_000_000,
            "invalid_boundary",
        )
        tiers = [[cap, first], [None, second]]
    return mid, dict(tiers=tiers, **extra)


def openai(doc, day):
    body = doc["openai"]
    require(
        "Prices per 1M tokens." in body and body.count("### Standard pricing data") == 1,
        "unit",
    )
    header, standard = body.split("### Standard pricing data")
    standard = standard.split('<a id="', 1)[0].split("\n##", 1)[0]
    cut = re.search(
        r"up to ([\d,]+) input tokens, including cached input\. Above \1 input tokens",
        header,
    )
    require(cut, "context_boundary")
    cap = int(cut[1].replace(",", ""))
    cols = [
        f"{length} context {meter}"
        for length in ("Short", "Long")
        for meter in ("input", "output", "cached input", "30m write", "12h write")
    ]
    for mid, *cells in markdown(standard, "| Model | " + " | ".join(cols) + " |"):
        if mid == f"gpt-5.4 (<{cap // 1000}K context length)" and "- Default snapshot: " + chr(
            96
        ) + "gpt-5.4-2026-03-05" + chr(96) in doc.get("snapshot", ""):
            require(cells[3:5] == cells[8:10] == ["-", "-"], "snapshot_meters")
            yield row(
                "gpt-5.4-2026-03-05",
                rates(TEXT, cells[:3]),
                cap,
                rates(TEXT, cells[5:8]),
            )
        if re.fullmatch(r"gpt-[0-9][a-z0-9.-]*", mid) and "-" not in cells:
            yield row(mid, rates(GPT, cells[:5]), cap, rates(GPT, cells[5:]))
    for mid, *cells in markdown(standard, "| Model | Input | Output | Cached input |"):
        if re.fullmatch(r"gpt-[a-z0-9.-]+", mid) and "-" not in cells:
            yield row(mid, rates(TEXT, cells))


def anthropic(doc, day):
    body = doc["anthropic"]
    require("All prices are in USD" in body, "unit")
    header = "| Model | Base input tokens | 5m cache writes | 1h cache writes | Cache hits and refreshes | Output tokens |"
    pairs = {}
    for name, *cells in markdown(body, header):
        # Preserve the original SKU when the official table marks it retired.
        name = name.split(" ([retired,", 1)[0]
        m = re.fullmatch(
            r"Claude (Fable|Opus|Sonnet|Haiku) (\d+(?:\.\d+)?)(?: \(for prompts (up to|over) ([\d,]+) tokens\))?",
            name,
        )
        if not m:
            continue
        mid = "claude-" + m[1].lower() + "-" + m[2].replace(".", "-")
        require(all("/ MTok" in v for v in cells), "unit")
        val = rates(CLAUDE, cells)
        if m[3]:
            key = (mid, int(m[4].replace(",", "")))
            group = pairs.setdefault(key, {})
            require(m[3] not in group, "duplicate_tier")
            group[m[3]] = val
        else:
            yield row(mid, val)
            if mid == "claude-haiku-4-5":
                yield row("claude-haiku-4-5-20251001", val)
    for (mid, cap), parts in pairs.items():
        yield row(mid, parts["up to"], cap, parts["over"])


def grok(doc, day):
    head = "| Model | Context | Input / 1M tokens | Cached input / 1M tokens | Output / 1M tokens |"
    pairs = {}
    for name, ctx, inp, cached, out in markdown(doc["grok"], head):
        m = re.fullmatch(r"(grok-\d+(?:\.\d+)?) \((<|≥) ([0-9]+)k prompt tokens\)", name)
        if m:
            group = pairs.setdefault((m[1], int(m[3]) * 1000), {})
            require(m[2] not in group, "duplicate_tier")
            group[m[2]] = rates(TEXT, [inp, out, cached])
    for (mid, cut), parts in pairs.items():
        # Core's first interval is inclusive. The supplier's first interval is strict.
        yield row(mid, parts["<"], cut - 1, parts["≥"])


def google_amount(text, day):
    # Storage and audio have other meters. A scheduled change applies only on
    # its stated date. Never pull a future number into today's text rate.
    text = re.split(r"\s+\$[\d.]+ / 1,000,000 tokens per hour", text)[0]
    when = re.fullmatch(
        r"(\$[\d.]+) through ([A-Za-z]+ \d+, \d{4})\. (\$[\d.]+) starting ([A-Za-z]+ \d+, \d{4})\.",
        text,
    )
    if when:
        old, new = (dt.datetime.strptime(t, "%B %d, %Y").date() for t in (when[2], when[4]))
        require(old + dt.timedelta(days=1) == new, "date_gap")
        return money(when[1] if day < new else when[3])
    m = re.fullmatch(
        r"(\$[\d.]+)(?: \(text(?: / (?:image|audio|video))*\)(?: \$[\d.]+ \(audio\))?)?",
        text,
    )
    require(m, "unrecognized_text_price")
    return money(m[1])


def google(doc, day):
    output = {}
    for body in doc["google"].split("\n## "):
        key = re.search(r"\{#(gemini-[\d.]+-flash(?:-lite)?)\}", body.split("\n", 1)[0])
        if not key:
            continue
        mid = key[1]
        if chr(96) + mid + chr(96) not in body[:180]:
            continue
        try:
            segment = body.split("\nStandard\n", 1)[1].split("</table>", 1)[0]
            tab = Tables(segment + "</table>").tables[0]
            require(
                tab[0] == ["Feature", "Free Tier", "Paid Tier, per 1M tokens in USD"],
                "wrong_columns",
            )
            found = {}
            for r in tab[1:]:
                if len(r) != 3:
                    continue
                field = {
                    "Input price": "input",
                    "Input price (text, image, video)": "input",
                    "Output price (including thinking tokens)": "output",
                    "Context caching price": "cache_read",
                }.get(r[0])
                if field:
                    require(field not in found, "duplicate_rate")
                    found[field] = google_amount(r[2], day)
            require(set(found) == set(TEXT), "incomplete")
        except (IndexError, ValueError):
            continue
        require(mid not in output, "duplicate_model")
        output[mid] = found
        yield row(mid, found)
    aliases = doc.get("redirects", "")
    for old, new in (
        ("3.7-flash", "3.8-flash"),
        ("3.5-flash", "3.6-flash"),
        ("2.5-flash", "3.5-flash-lite"),
    ):
        mid, target = "gemini-" + old, "gemini-" + new
        marker = chr(96) + target + chr(96) + " (" + chr(96) + mid + chr(96)
        if mid in output or target not in output or marker not in aliases:
            continue
        notice = aliases.split(marker, 1)[1].split("\n")[0]
        if "automatically routes API requests to " + chr(96) + target + chr(96) in notice:
            if mid == "gemini-2.5-flash" and (
                "Gemini 3.5 Flash-Lite rates" not in aliases or day < dt.date(2026, 12, 1)
            ):
                continue
            yield row(mid, output[target], billed_as=target)


def deepseek(doc, day):
    content = doc["deepseek"]
    plain = compact(re.sub("<[^>]*>", " ", content))
    require(
        "Peak hours are 01:00 - 04:00 and 06:00 - 10:00 UTC, Monday through Friday, excluding Chinese public holidays."
        in plain,
        "calendar_changed",
    )
    tab = Tables(content).tables[0]
    version = next(r for r in tab if r and r[0] == "MODEL VERSION")
    require(
        len(version) == 3
        and re.fullmatch(r"DeepSeek-V4\.1-Flash-\d+", version[1], re.I)
        and re.fullmatch(r"DeepSeek-V4-Pro-\d+", version[2], re.I),
        "version_changed",
    )
    start = next(n for n, r in enumerate(tab) if r and r[0].startswith("PRICING"))
    off, peak = ({}, {}), ({}, {})
    for n, (label, k) in enumerate(
        [
            ("1M INPUT TOKENS (CACHE HIT)", "cache_read"),
            ("1M INPUT TOKENS (CACHE MISS)", "input"),
            ("1M OUTPUT TOKENS", "output"),
        ]
    ):
        a, b = tab[start + 2 * n : start + 2 * n + 2]
        require(
            a[-4:-2] == [label, "OFF-PEAK"] and b[:-2] == ["PEAK"],
            "unexpected_schedule",
        )
        for i in [0, 1]:
            off[i][k] = money(a[-2 + i])
            peak[i][k] = money(b[-2 + i])
            require(off[i][k] * 2 == peak[i][k], "discount_changed")
    for i, m in enumerate(("deepseek-v4.1-flash", "deepseek-v4-pro")):
        yield row(m, off[i], peak=peak[i])


def kimi(doc, day):
    # The rendered table also appears as literal strings inside the public page.
    # Extract only exact data cells. Never evaluate embedded page code.
    html = doc["kimi"]
    sep = chr(96)
    seen = set()
    for chunk in html.split("rows:[[")[1:]:
        first = chunk.split("]]", 1)[0]
        if "kimi-k3.1-pro" not in first:
            continue
        start = html.find("rows:[[" + first)
        labels = re.findall(
            r"(?:children|title):" + sep + r"([^" + sep + r"]+)" + sep,
            html[max(0, start - 1800) : start],
        )
        require(
            labels[-6:] == ["Model", "Input", "Output", "Cached Input", "5m writes", "1h writes"],
            "kimi_columns",
        )
        for part in first.split("],["):
            fields = re.findall(sep + "([^" + sep + "]+)" + sep, part)
            if len(fields) < 2 or fields[1] not in ("kimi-k3", "kimi-k3.1-pro"):
                continue
            mid = fields[1]
            require(
                len(fields) == 7 and all(v.endswith(" / MTok") for v in fields[2:]),
                "kimi_meters",
            )
            values = rates((*TEXT, "cache_write", "cache_write_1h"), fields[2:])
            marker = (mid, tuple(values.values()))
            if marker not in seen:
                seen.add(marker)
                yield row(mid, values)


def minimax(doc, day):
    s = doc["minimax"].split("[accordion] Legacy Models", 1)[1].split("[tab] Priority", 1)[0]
    require("[tab] Standard" in s, "no_standard")
    s = s.replace("> > |", "|").replace("\\$", "$")
    header = "| **Model** | **Input** $ / M tokens | **Output** $ / M tokens | **Prompt caching Read** $ / M tokens |"
    values = {}
    for name, *cells in markdown(s, header):
        m = re.fullmatch(
            r"\*\*MiniMax-M3\*\* (≤|>) (\d+)k input tokens\\?(?:\*)?(?: Permanent \d+% off)?",
            name,
        )
        if m:
            require(m[1] not in values, "duplicate_tier")
            values[m[1]] = (
                int(m[2]) * 1000,
                rates(TEXT, [re.sub(r"^~~\$[\d.]+~~ ", "", v) for v in cells]),
            )
    require(values["≤"][0] == values[">"][0], "mixed_tiers")
    yield row("minimax-m3", values["≤"][1], values["≤"][0], values[">"][1])


def zai(doc, day):
    s = doc["zai"].split("### Latest Models", 1)[1].split("\n#", 1)[0]
    require("Prices per 1M tokens." in s, "unit")
    for mid, inp, cached, storage, out in markdown(
        s, "| Model | Input | Cached Input | Cached Input Storage | Output |"
    ):
        if re.fullmatch(r"GLM-[0-9.]+(?:-Flash)?", mid):
            require(storage in ("Limited-time Free", "Free"), "storage_changed")
            yield row(mid.lower(), rates(TEXT, [inp, out, cached]))


def qwen(doc, day):
    # Match the International SKU only. Cache reads for this model do not use
    # the generic 10% discount. Never interpolate a missing per-model amount.
    tab = Tables(doc["qwen"]).tables[0]
    require(
        tab[0][:2] == ["Model ID", "Service Deployment Scope"]
        and tab[0][4] == "Input unit price (per million tokens)"
        and tab[0][5].startswith("Output unit price (per million tokens)"),
        "qwen_columns",
    )
    details = doc["qwen_cache"].split(">Model Price ", 1)[1].split("<h2", 1)[0]
    section = details.split("Singapore</h4><p>Deployment scope: International</p>", 1)[1].split(
        "</section>", 1
    )[0]
    quoted = Tables(section).tables[0]
    require(quoted[0] == ["Billing item", "Price (USD)", "Unit"], "qwen_currency")
    fields = {
        "Input": "input",
        "Output": "output",
        "Input (cache hit)": "cache_read",
        "Explicit cache creation": "cache_write",
    }
    value = {}
    for k, v, unit in quoted[1:]:
        if k in fields:
            require(unit == "Per million tokens" and fields[k] not in value, "qwen_meters")
            value[fields[k]] = money("$" + v)
    require(value.keys() == set(fields.values()), "incomplete_qwen")
    for r in tab:
        if len(r) >= 6 and r[0].split(" ")[0] == "qwen3.8-max" and r[1] == "International":
            require(
                r[2] == "Non-thinking and thinking modes" and r[3] == "0<Token≤1M",
                "qwen_band",
            )
            require(
                value["input"] == money(r[4]) and value["output"] == money(r[5]),
                "qwen_conflict",
            )
            yield row("qwen3.8-max", value)


PARSERS = (openai, anthropic, google, grok, deepseek, kimi, minimax, zai, qwen)


def collect(doc, day):
    output = {}
    unavailable = []
    for parser in PARSERS:
        try:
            entries = list(parser(doc, day))
            require(
                entries and len({m for m, _ in entries}) == len(entries),
                "ambiguous_model",
            )
            for mid, quote in entries:
                quote["vendor"] = parser.__name__
                output[mid] = quote
        except (
            ValueError,
            TypeError,
            IndexError,
            KeyError,
            StopIteration,
            ArithmeticError,
        ):
            unavailable.append(parser.__name__)
    return dict(prices=output, unavailable=unavailable)


def live():
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        docs = dict(zip(URLS, pool.map(fetch, URLS)))
    return collect(docs, dt.datetime.now(dt.timezone.utc).date())


if __name__ == "__main__":
    print(json.dumps(live(), separators=(",", ":")))
