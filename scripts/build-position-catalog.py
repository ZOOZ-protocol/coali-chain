#!/usr/bin/env python3
"""Build the public position catalog from official sources.

Sources:
- CIA World Leaders (OpenSanctions FtM dump of cia.gov/resources/world-leaders)
- US cabinet posts (CIA lists foreign governments only)
- UN and international organisation posts
- Justice and parliament posts that those lists omit
- Existing Coalichain / Emunify ids 24-60 (kept, never reused)

A post is an office (Prime Minister of France), not a named office-holder.
Duplicate rule: same key + same country is one post.
"""

from __future__ import annotations

import hashlib
import json
import re
import unicodedata
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CIA_PATH = Path("/tmp/cia-world-leaders.ftm.json")
OUT_RS = ROOT / "pallets/coali-ledger/src/catalog.rs"
OUT_TS = ROOT / "sdk/src/catalog.ts"
OUT_JSON = ROOT / "docs/position-catalog.json"

# Existing ids that must not change. Israel 3 / Emunify already use them.
RESERVED = {
    ("IL", "prime_minister"): 24,
    ("IL", "supreme_court_president"): 25,
    ("IL", "supreme_court_justice"): 26,
    ("IL", "attorney_general"): 27,
    ("IL", "state_attorney"): 28,
    ("IL", "justice_minister"): 29,
    ("IL", "national_hasbara_head"): 31,
    ("IL", "foreign_minister"): 32,
    ("IL", "un_ambassador"): 33,
    ("IL", "us_ambassador"): 34,
    ("IL", "diaspora_minister"): 35,
    ("IL", "army_spokesperson"): 36,
    ("IL", "knesset_member"): 37,
    ("IL", "defense_minister"): 38,
    ("IL", "finance_minister"): 39,
    ("IL", "education_minister"): 40,
    ("IL", "health_minister"): 41,
    ("IL", "economy_minister"): 42,
    ("IL", "interior_minister"): 43,
    ("IL", "transport_minister"): 44,
    ("IL", "culture_sports_minister"): 45,
    ("IL", "energy_minister"): 46,
    ("IL", "agriculture_minister"): 47,
    ("IL", "communications_minister"): 48,
    ("IL", "aliyah_minister"): 49,
    ("IL", "tourism_minister"): 50,
    ("IL", "science_minister"): 51,
    ("IL", "environment_minister"): 52,
    ("IL", "housing_minister"): 53,
    ("IL", "national_security_minister"): 54,
    ("IL", "knesset_speaker"): 55,
    ("IL", "heritage_minister"): 56,
    ("IL", "religious_services_minister"): 57,
    ("IL", "social_equality_minister"): 58,
    ("IL", "women_status_minister"): 59,
    ("IL", "settlement_minister"): 60,
}

RESERVED_META = {
    24: ("prime_minister", 22, "IL", "Prime Minister", "Premier ministre", "ראש הממשלה"),
    25: ("supreme_court_president", 5, "IL", "Supreme Court President", "Président de la Cour suprême", "נשיא בית המשפט העליון"),
    26: ("supreme_court_justice", 5, "IL", "Supreme Court Justice", "Juge à la Cour suprême", "שופט בית המשפט העליון"),
    27: ("attorney_general", 5, "IL", "Attorney General", "Conseiller juridique du gouvernement", "היועץ המשפטי לממשלה"),
    28: ("state_attorney", 5, "IL", "State Attorney", "Procureur de l'État", "פרקליט המדינה"),
    29: ("justice_minister", 5, "IL", "Minister of Justice", "Ministre de la Justice", "שר המשפטים"),
    31: ("national_hasbara_head", 30, "IL", "Head of National Public Diplomacy", "Chef de la diplomatie publique", "ראש מערך ההסברה הלאומי"),
    32: ("foreign_minister", 19, "IL", "Foreign Minister", "Ministre des Affaires étrangères", "שר החוץ"),
    33: ("un_ambassador", 19, "IL", "Ambassador to the UN", "Ambassadeur à l'ONU", 'שגריר באו"ם'),
    34: ("us_ambassador", 19, "IL", "Ambassador to the US", "Ambassadeur aux États-Unis", 'שגריר בארה"ב'),
    35: ("diaspora_minister", 19, "IL", "Minister of Diaspora Affairs", "Ministre de la Diaspora", "השר לתפוצות"),
    36: ("army_spokesperson", 2, "IL", "Army Spokesperson", "Porte-parole de l'armée", 'דובר הצבא'),
    37: ("knesset_member", 22, "IL", "Knesset Member", "Membre de la Knesset", "חבר כנסת"),
    38: ("defense_minister", 2, "IL", "Minister of Defense", "Ministre de la Défense", "שר הביטחון"),
    39: ("finance_minister", 1, "IL", "Minister of Finance", "Ministre des Finances", "שר האוצר"),
    40: ("education_minister", 3, "IL", "Minister of Education", "Ministre de l'Éducation", "שר החינוך"),
    41: ("health_minister", 4, "IL", "Minister of Health", "Ministre de la Santé", "שר הבריאות"),
    42: ("economy_minister", 1, "IL", "Minister of Economy", "Ministre de l'Économie", "שר הכלכלה"),
    43: ("interior_minister", 18, "IL", "Minister of the Interior", "Ministre de l'Intérieur", "שר הפנים"),
    44: ("transport_minister", 7, "IL", "Minister of Transport", "Ministre des Transports", "שר התחבורה"),
    45: ("culture_sports_minister", 12, "IL", "Minister of Culture and Sport", "Ministre de la Culture et du Sport", "שר התרבות והספורט"),
    46: ("energy_minister", 11, "IL", "Minister of Energy", "Ministre de l'Énergie", "שר האנרגיה"),
    47: ("agriculture_minister", 10, "IL", "Minister of Agriculture", "Ministre de l'Agriculture", "שר החקלאות"),
    48: ("communications_minister", 16, "IL", "Minister of Communications", "Ministre des Communications", "שר התקשורת"),
    49: ("aliyah_minister", 18, "IL", "Minister of Aliyah and Integration", "Ministre de l'Aliyah et de l'Intégration", "שר העלייה והקליטה"),
    50: ("tourism_minister", 14, "IL", "Minister of Tourism", "Ministre du Tourisme", "שר התיירות"),
    51: ("science_minister", 15, "IL", "Minister of Science and Technology", "Ministre de la Science et de la Technologie", "שר המדע והטכנולוגיה"),
    52: ("environment_minister", 6, "IL", "Minister of Environmental Protection", "Ministre de la Protection de l'environnement", "שר להגנת הסביבה"),
    53: ("housing_minister", 8, "IL", "Minister of Construction and Housing", "Ministre de la Construction et du Logement", "שר הבינוי והשיכון"),
    54: ("national_security_minister", 2, "IL", "Minister of National Security", "Ministre de la Sécurité nationale", "שר לביטחון לאומי"),
    55: ("knesset_speaker", 22, "IL", "Speaker of the Knesset", "Président de la Knesset", 'יו"ר הכנסת'),
    56: ("heritage_minister", 12, "IL", "Minister of Heritage", "Ministre du Patrimoine", "שר המורשת"),
    57: ("religious_services_minister", 18, "IL", "Minister of Religious Services", "Ministre des Services religieux", "השר לשירותי דת"),
    58: ("social_equality_minister", 17, "IL", "Minister of Social Equality", "Ministre de l'Égalité sociale", "השר לשוויון חברתי"),
    59: ("women_status_minister", 20, "IL", "Minister for the Advancement of Women", "Ministre de la Condition féminine", "השר לקידום מעמד האישה"),
    60: ("settlement_minister", 8, "IL", "Minister of Settlement", "Ministre de la Colonisation", "שר ההתיישבות"),
}

# Canonical office -> (key, domain). First matching rule wins.
RULES: list[tuple[re.Pattern[str], str, int]] = [
    (re.compile(r"permanent representative to the un|permanent observer to the un|ambassador to the un"), "un_ambassador", 19),
    (re.compile(r"ambassador to the us"), "us_ambassador", 19),
    (re.compile(r"central bank|bank of "), "central_bank_governor", 1),
    (re.compile(r"deputy prime minister"), "deputy_prime_minister", 22),
    (re.compile(r"vice president"), "vice_president", 22),
    (re.compile(r"^(president|king|queen|emperor|sultan|amir|emir|grand duke|prince|governor general|head of state)\b"), "head_of_state", 22),
    (re.compile(r"prime minister|head of government|premier\b"), "prime_minister", 22),
    (re.compile(r"speaker|president of the (national assembly|parliament|knesset)|knesset speaker"), "parliament_speaker", 22),
    (re.compile(r"supreme court president|chief justice|president of the constitutional court|president, court"), "supreme_court_president", 5),
    (re.compile(r"attorney general"), "attorney_general", 5),
    (re.compile(r"prosecutor general|public prosecutor|state attorney"), "prosecutor_general", 5),
    (re.compile(r"minister of justice|minister for justice|secretary of justice|lord chancellor|keeper of the seals|minister of legal"), "justice_minister", 5),
    (re.compile(r"foreign affairs|foreign minister|europe & foreign|international relations|external affairs"), "foreign_minister", 19),
    (re.compile(r"diaspora"), "diaspora_minister", 19),
    (re.compile(r"minister of defense|minister of defence|minister of national defense|minister of the armies|secretary of defense"), "defense_minister", 2),
    (re.compile(r"national security"), "national_security_minister", 2),
    (re.compile(r"minister of finance|secretary of the treasury|minister of economy & finance"), "finance_minister", 1),
    (re.compile(r"minister of economy|minister of commerce|secretary of commerce"), "economy_minister", 1),
    (re.compile(r"central bank|bank of "), "central_bank_governor", 1),
    (re.compile(r"minister of education|minister of national education|secretary of education|minister for education"), "education_minister", 3),
    (re.compile(r"higher education"), "higher_education_minister", 3),
    (re.compile(r"minister of health|public health|secretary of health"), "health_minister", 4),
    (re.compile(r"environment|ecological|climate"), "environment_minister", 6),
    (re.compile(r"minister of transport|minister of transportation|secretary of transportation"), "transport_minister", 7),
    (re.compile(r"housing|construction"), "housing_minister", 8),
    (re.compile(r"minister of energy|secretary of energy"), "energy_minister", 11),
    (re.compile(r"agriculture"), "agriculture_minister", 10),
    (re.compile(r"communications|information"), "communications_minister", 16),
    (re.compile(r"tourism"), "tourism_minister", 14),
    (re.compile(r"science|technology|innovation"), "science_minister", 15),
    (re.compile(r"culture & sports|culture and sport"), "culture_sports_minister", 12),
    (re.compile(r"minister of culture"), "culture_minister", 12),
    (re.compile(r"youth & sports|minister of sports|minister of sport"), "sports_minister", 13),
    (re.compile(r"minister of (the )?interior|home affairs|internal affairs|homeland"), "interior_minister", 18),
    (re.compile(r"labor|labour|employment"), "labor_minister", 17),
    (re.compile(r"welfare|social security|social affairs|social equality"), "welfare_minister", 17),
    (re.compile(r"family|women|gender"), "family_minister", 20),
    (re.compile(r"religious"), "religious_services_minister", 18),
    (re.compile(r"heritage"), "heritage_minister", 12),
    (re.compile(r"aliyah|absorption|immigration"), "immigration_minister", 18),
]

FR_COMMON = {
    "head_of_state": "Chef de l'État",
    "prime_minister": "Premier ministre",
    "deputy_prime_minister": "Vice-Premier ministre",
    "vice_president": "Vice-président",
    "parliament_speaker": "Président du Parlement",
    "parliament_member": "Parlementaire",
    "supreme_court_president": "Président de la Cour suprême",
    "supreme_court_justice": "Juge à la Cour suprême",
    "attorney_general": "Procureur général",
    "prosecutor_general": "Procureur général",
    "state_attorney": "Procureur de l'État",
    "justice_minister": "Ministre de la Justice",
    "constitutional_court_president": "Président de la Cour constitutionnelle",
    "ombudsman": "Médiateur",
    "foreign_minister": "Ministre des Affaires étrangères",
    "un_ambassador": "Ambassadeur à l'ONU",
    "us_ambassador": "Ambassadeur aux États-Unis",
    "defense_minister": "Ministre de la Défense",
    "finance_minister": "Ministre des Finances",
    "interior_minister": "Ministre de l'Intérieur",
    "central_bank_governor": "Gouverneur de la banque centrale",
    "un_secretary_general": "Secrétaire général de l'ONU",
}

HE_COMMON = {
    "head_of_state": "ראש המדינה",
    "prime_minister": "ראש הממשלה",
    "parliament_speaker": "יושב ראש הפרלמנט",
    "parliament_member": "חבר פרלמנט",
    "supreme_court_president": "נשיא בית המשפט העליון",
    "justice_minister": "שר המשפטים",
    "foreign_minister": "שר החוץ",
    "un_ambassador": 'שגריר באו"ם',
}

US_POSTS = [
    ("President", "head_of_state", 22),
    ("Vice President", "vice_president", 22),
    ("Speaker of the House", "parliament_speaker", 22),
    ("Senate Majority Leader", "senate_majority_leader", 22),
    ("Chief Justice", "supreme_court_president", 5),
    ("Attorney General", "attorney_general", 5),
    ("Secretary of State", "foreign_minister", 19),
    ("Secretary of the Treasury", "finance_minister", 1),
    ("Secretary of Defense", "defense_minister", 2),
    ("Secretary of the Interior", "interior_minister", 18),
    ("Secretary of Agriculture", "agriculture_minister", 10),
    ("Secretary of Commerce", "economy_minister", 1),
    ("Secretary of Labor", "labor_minister", 17),
    ("Secretary of Health and Human Services", "health_minister", 4),
    ("Secretary of Housing and Urban Development", "housing_minister", 8),
    ("Secretary of Transportation", "transport_minister", 7),
    ("Secretary of Energy", "energy_minister", 11),
    ("Secretary of Education", "education_minister", 3),
    ("Secretary of Veterans Affairs", "veterans_minister", 17),
    ("Secretary of Homeland Security", "homeland_security_minister", 2),
    ("Ambassador to the United Nations", "un_ambassador", 19),
    ("Chair of the Federal Reserve", "central_bank_governor", 1),
    ("Member of Congress", "parliament_member", 22),
]

INTL_POSTS = [
    ("UN", "un_secretary_general", 19, "UN Secretary-General", "Secrétaire général de l'ONU", 'מזכ"ל האו"ם'),
    ("UN", "un_deputy_secretary_general", 19, "UN Deputy Secretary-General", "Vice-Secrétaire général de l'ONU", 'סגן מזכ"ל האו"ם'),
    ("UN", "un_general_assembly_president", 19, "President of the UN General Assembly", "Président de l'Assemblée générale de l'ONU", 'נשיא העצרת הכללית של האו"ם'),
    ("UN", "icj_president", 5, "President of the International Court of Justice", "Président de la Cour internationale de Justice", "נשיא בית הדין הבין-לאומי לצדק"),
    ("UN", "icc_prosecutor", 5, "Prosecutor of the International Criminal Court", "Procureur de la Cour pénale internationale", "תובע בית הדין הפלילי הבין-לאומי"),
    ("UN", "icc_president", 5, "President of the International Criminal Court", "Président de la Cour pénale internationale", "נשיא בית הדין הפלילי הבין-לאומי"),
    ("UN", "who_director_general", 4, "WHO Director-General", "Directeur général de l'OMS", 'מנכ"ל ארגון הבריאות העולמי'),
    ("UN", "imf_managing_director", 1, "IMF Managing Director", "Directrice générale du FMI", 'מנכ"ל קרן המטבע'),
    ("UN", "world_bank_president", 1, "World Bank President", "Président de la Banque mondiale", "נשיא הבנק העולמי"),
    ("UN", "wto_director_general", 1, "WTO Director-General", "Directeur général de l'OMC", 'מנכ"ל ארגון הסחר העולמי'),
    ("UN", "iaea_director_general", 15, "IAEA Director General", "Directeur général de l'AIEA", 'מנכ"ל סבא"א'),
    ("UN", "unesco_director_general", 12, "UNESCO Director-General", "Directrice générale de l'UNESCO", 'מנכ"ל אונסק"ו'),
    ("UN", "ilo_director_general", 17, "ILO Director-General", "Directeur général de l'OIT", 'מנכ"ל ארגון העבודה'),
    ("UN", "fao_director_general", 10, "FAO Director-General", "Directeur général de la FAO", 'מנכ"ל ארגון המזון'),
    ("EU", "eu_commission_president", 22, "President of the European Commission", "Président de la Commission européenne", "נשיא הנציבות האירופית"),
    ("EU", "eu_council_president", 22, "President of the European Council", "Président du Conseil européen", "נשיא המועצה האירופית"),
    ("EU", "eu_parliament_president", 22, "President of the European Parliament", "Présidente du Parlement européen", "נשיא הפרלמנט האירופי"),
    ("EU", "ecb_president", 1, "President of the European Central Bank", "Présidente de la Banque centrale européenne", "נשיא הבנק המרכזי האירופי"),
    ("EU", "eu_foreign_policy_chief", 19, "EU High Representative for Foreign Affairs", "Haut représentant de l'UE pour les affaires étrangères", "הנציג העליון של האיחוד לענייני חוץ"),
    ("EU", "eu_court_of_justice_president", 5, "President of the Court of Justice of the EU", "Président de la Cour de justice de l'UE", "נשיא בית הדין של האיחוד האירופי"),
    ("NT", "nato_secretary_general", 2, "NATO Secretary General", "Secrétaire général de l'OTAN", 'מזכ"ל נאט"ו'),
]

JUSTICE_EXTRAS = [
    ("supreme_court_president", 5, "Supreme Court President", "Président de la Cour suprême", "נשיא בית המשפט העליון"),
    ("supreme_court_justice", 5, "Supreme Court Justice", "Juge à la Cour suprême", "שופט בית המשפט העליון"),
    ("attorney_general", 5, "Attorney General", "Procureur général", "היועץ המשפטי"),
    ("prosecutor_general", 5, "Prosecutor General", "Procureur général", "התובע הכללי"),
    ("constitutional_court_president", 5, "Constitutional Court President", "Président de la Cour constitutionnelle", "נשיא בית המשפט החוקתי"),
    ("ombudsman", 5, "Ombudsman", "Médiateur", "נציב תלונות הציבור"),
]

PARLIAMENT_EXTRAS = [
    ("parliament_speaker", 22, "Speaker of Parliament", "Président du Parlement", "יושב ראש הפרלמנט"),
    ("parliament_member", 22, "Member of Parliament", "Parlementaire", "חבר פרלמנט"),
]


def fold(text: str) -> str:
    text = unicodedata.normalize("NFKD", text)
    text = "".join(ch for ch in text if not unicodedata.combining(ch))
    return text.replace("'", "'").replace("'", "'").replace(""", '"').replace(""", '"')


def slug_key(title: str) -> str:
    s = fold(title).lower()
    s = s.replace("&", " and ")
    s = re.sub(r"[^a-z0-9]+", "_", s).strip("_")
    if not s:
        s = "post"
    if len(s) <= 32:
        return s
    digest = hashlib.sha1(s.encode()).hexdigest()[:7]
    return f"{s[:24]}_{digest}"


def classify(title: str) -> tuple[str, int]:
    t = fold(title).lower()
    t = re.sub(r"\s+", " ", t).strip()
    for pat, key, domain in RULES:
        if pat.search(t):
            return key, domain
    return slug_key(title), 21


def load_cia() -> list[tuple[str, str]]:
    rows = []
    with CIA_PATH.open() as f:
        for line in f:
            o = json.loads(line)
            if o.get("schema") != "Position":
                continue
            props = o.get("properties") or {}
            title = (props.get("name") or [""])[0].strip()
            country = (props.get("country") or [""])[0].upper()
            if title and len(country) == 2:
                rows.append((country, title))
    return rows


def add(catalog: dict, country: str, key: str, domain: int, en: str, fr: str | None = None, he: str | None = None, source: str = ""):
    pair = (country, key)
    if pair in catalog:
        return
    reserved_id = RESERVED.get(pair)
    catalog[pair] = {
        "id": reserved_id,
        "key": key,
        "domain": domain,
        "country": country,
        "en": en,
        "fr": fr or FR_COMMON.get(key) or en,
        "he": he or HE_COMMON.get(key) or en,
        "source": source,
    }


def main() -> None:
    if not CIA_PATH.exists():
        raise SystemExit(f"missing {CIA_PATH}")

    catalog: dict[tuple[str, str], dict] = {}

    for id_, (key, domain, country, en, fr, he) in RESERVED_META.items():
        add(catalog, country, key, domain, en, fr, he, "existing")

    countries = set()
    il_titles = {
        "prime minister": ("prime_minister", 22),
        "minister of justice": ("justice_minister", 5),
        "minister of foreign affairs": ("foreign_minister", 19),
        "permanent representative to the un, new york": ("un_ambassador", 19),
        "ambassador to the us": ("us_ambassador", 19),
        "minister of diaspora affairs & social equality": ("diaspora_minister", 19),
        "minister of defense": ("defense_minister", 2),
        "minister of finance": ("finance_minister", 1),
        "minister of education": ("education_minister", 3),
        "minister of health": ("health_minister", 4),
        "minister of economy & industry": ("economy_minister", 1),
        "minister of interior": ("interior_minister", 18),
        "minister of transportation": ("transport_minister", 7),
        "minister of culture & sports": ("culture_sports_minister", 12),
        "minister of energy and infrastructure": ("energy_minister", 11),
        "minister of agriculture": ("agriculture_minister", 10),
        "minister of communications": ("communications_minister", 16),
        "minister of aliyah & absorption": ("aliyah_minister", 18),
        "minister of tourism": ("tourism_minister", 14),
        "minister of innovation, science, and technology": ("science_minister", 15),
        "minister of environmental protection": ("environment_minister", 6),
        "minister of construction & housing": ("housing_minister", 8),
        "minister of national security": ("national_security_minister", 2),
        "minister of heritage": ("heritage_minister", 12),
        "minister of religious affairs": ("religious_services_minister", 18),
    }
    for country, title in load_cia():
        countries.add(country)
        folded = fold(title).lower()
        if country == "IL" and folded in il_titles:
            key, domain = il_titles[folded]
        else:
            key, domain = classify(title)
        add(catalog, country, key, domain, title, source="cia-world-leaders")

    countries.add("US")
    countries.add("PS")
    for title, key, domain in US_POSTS:
        add(catalog, "US", key, domain, title, source="us-cabinet")

    for title, key, domain in [
        ("President", "head_of_state", 22),
        ("Prime Minister", "prime_minister", 22),
        ("Speaker of the Legislative Council", "parliament_speaker", 22),
        ("Minister of Justice", "justice_minister", 5),
        ("Minister of Foreign Affairs", "foreign_minister", 19),
        ("Attorney General", "attorney_general", 5),
        ("Chief Justice", "supreme_court_president", 5),
        ("Permanent Observer to the UN, New York", "un_ambassador", 19),
    ]:
        add(catalog, "PS", key, domain, title, source="palestine")

    for country, key, domain, en, fr, he in INTL_POSTS:
        add(catalog, country, key, domain, en, fr, he, "international")

    for country in sorted(countries):
        for key, domain, en, fr, he in JUSTICE_EXTRAS:
            add(catalog, country, key, domain, en, fr, he, "justice")
        for key, domain, en, fr, he in PARLIAMENT_EXTRAS:
            if country == "IL" and key == "parliament_speaker":
                continue
            if country == "IL" and key == "parliament_member":
                continue
            add(catalog, country, key, domain, en, fr, he, "parliament")

    # Assign ids: reserved first, then the rest from 61.
    used_ids = {row["id"] for row in catalog.values() if row["id"] is not None}
    next_id = 61
    ordered = []
    for pair, row in catalog.items():
        if row["id"] is None:
            while next_id in used_ids:
                next_id += 1
            row["id"] = next_id
            used_ids.add(next_id)
            next_id += 1
        ordered.append(row)
    ordered.sort(key=lambda r: r["id"])

    # Safety: unique ids, unique (country, key), keys <= 32.
    ids = [r["id"] for r in ordered]
    assert len(ids) == len(set(ids)), "duplicate ids"
    pairs = [(r["country"], r["key"]) for r in ordered]
    assert len(pairs) == len(set(pairs)), "duplicate country+key"
    for r in ordered:
        assert 1 <= len(r["key"]) <= 32, r
        assert r["key"].replace("_", "").isalnum(), r
        assert len(r["country"]) == 2 and r["country"].isupper(), r
        if r["id"] <= 60:
            assert r["country"] == "IL"

    extra = [r for r in ordered if r["id"] >= 37]

    rs = [
        "//! Public position catalog. Generated by `scripts/build-position-catalog.py`.",
        "//! Ids 1-36 stay the original registry. Ids 37-60 are the posts Emunify already uses.",
        "//! Later ids are official posts from CIA World Leaders, US cabinet, UN/EU/NATO,",
        "//! plus justice and parliament posts. A post is an office, not a named person.",
        "",
        "/// (id, key, domain, country) of every position after the original 36.",
        "pub const CATALOG_POSITIONS: &[(u32, &[u8], u32, [u8; 2])] = &[",
    ]
    for r in extra:
        rs.append(
            f'	({r["id"]}, b"{r["key"]}", {r["domain"]}, *b"{r["country"]}"),'
        )
    rs.append("];")
    rs.append("")
    OUT_RS.write_text("\n".join(rs) + "\n")

    def ts_escape(s: str) -> str:
        return s.replace("\\", "\\\\").replace('"', '\\"')

    ts = [
        "/** Generated by scripts/build-position-catalog.py. Do not edit by hand. */",
        'import type { Category } from "./categories.js";',
        "",
        "export const CATALOG_POSITIONS: readonly Category[] = [",
    ]
    for r in extra:
        ts.append(
            "  { "
            f'id: {r["id"]}, key: "{r["key"]}", kind: "position", domain: {r["domain"]}, '
            f'country: "{r["country"]}", en: "{ts_escape(r["en"])}", '
            f'fr: "{ts_escape(r["fr"])}", he: "{ts_escape(r["he"])}" '
            "},"
        )
    ts.append("];")
    ts.append("")
    OUT_TS.write_text("\n".join(ts) + "\n")

    OUT_JSON.write_text(
        json.dumps(
            {
                "generated_from": [
                    "CIA World Leaders via OpenSanctions us_cia_world_leaders",
                    "US cabinet posts",
                    "UN / EU / NATO official posts",
                    "justice and parliament posts per country",
                    "existing Coalichain / Emunify ids 24-60",
                ],
                "rule": "one post per (key, country); a post is an office, not a named person",
                "count": len(ordered),
                "positions": ordered,
            },
            ensure_ascii=False,
            indent=2,
        )
        + "\n"
    )

    print(f"positions {len(ordered)} extra_on_chain {len(extra)} countries {len({r['country'] for r in ordered})}")
    print(f"wrote {OUT_RS}")
    print(f"wrote {OUT_TS}")
    print(f"wrote {OUT_JSON}")


if __name__ == "__main__":
    main()
