// Search texts of every filter and search field (user, 2026-12-08): `|` separates alternatives – "ar|az" finds "bar"
// and "baz". Inside one alternative a field keeps its rule: the whole text as one substring ("phrase") or every word
// somewhere ("words"). Case is ignored. Same rules as `molecp_core::search` in Rust – the panel shows hits from here,
// Return connects the first hit found there.

type Field = string | null | undefined;

export interface SearchQuery {
  /** No alternative left (empty text, only `|`): filters show everything, searches nothing. */
  readonly empty: boolean;
  /** The terms (lower case) of every alternative – for ranking what `matches` found. */
  readonly alternatives: readonly (readonly string[])[];
  /** One alternative has all its terms in the fields; each field on its own. An empty query matches everything. */
  matches(...fields: Field[]): boolean;
}

function parse(text: string, terms: (alt: string) => string[]): SearchQuery {
  const alternatives = text
    .toLowerCase()
    .split("|")
    .map((alt) => alt.trim())
    .filter(Boolean)
    .map(terms);
  return {
    empty: alternatives.length === 0,
    alternatives,
    matches(...fields: Field[]) {
      if (!alternatives.length) return true;
      const lower = fields.map((f) => (f ?? "").toLowerCase());
      return alternatives.some((t) => t.every((term) => lower.some((f) => f.includes(term))));
    },
  };
}

/** Filter fields: each alternative is one substring. */
export const phraseQuery = (text: string): SearchQuery => parse(text, (alt) => [alt]);

/** Each alternative is a list of words that must all be found (in any order). */
export const wordsQuery = (text: string): SearchQuery => parse(text, (alt) => alt.split(/\s+/).filter(Boolean));
