//! The one jq program of the full mode (ADR 0062): runs on the server as `jq -n -R -c --argjson p <params>
//! <PROGRAM>` over the log lines (oldest file first) and prints one [`Outcome`](crate::eval::Outcome) JSON.
//!
//! Safety: the program text is fixed – everything a request contains (field names, values, the pattern, csv
//! columns, the time layout) reaches jq only inside the `$p` JSON argument and is used as data (object keys, compared
//! values, code point arrays). The program uses no `env` / `$ENV`, `input_filename`, `include` / `import`, regular
//! expressions (`test`, `match`, `sub`, `splits` – not every jq build has them, and no pattern of a request may run
//! as one) and never slurps (`-s`): lines stream through `reduce inputs`. Strings are handled as code point arrays
//! (`explode`): jq 1.6 counts `index` positions in bytes. Every rule mirrors `parse` / `query` / `eval`; `tests/jq.rs`
//! compares both on the same lines.

use molecp_core::log_format::{FieldKind, Piece, TimeLayout, TimeToken};
use serde_json::{Value, json};

use crate::eval::{Metric, Mode, Order, Request};
use crate::parse::{LineParser, Shape};

/// Oldest jq the full mode accepts (the probe falls back to the reduced mode below it).
pub const MIN_VERSION: (u32, u32) = (1, 6);

/// `jq-1.6`, `jq-1.7.1`, `jq version 1.5` → (major, minor).
pub fn parse_version(text: &str) -> Option<(u32, u32)> {
    let t = text.trim();
    let t = t
        .strip_prefix("jq-")
        .or_else(|| t.strip_prefix("jq version "))
        .unwrap_or(t);
    let mut parts = t.split(|c: char| !c.is_ascii_digit()).filter(|p| !p.is_empty());
    Some((
        parts.next()?.parse().ok()?,
        parts.next().and_then(|m| m.parse().ok()).unwrap_or(0),
    ))
}

pub fn version_ok(text: &str) -> bool {
    parse_version(text).is_some_and(|v| v >= MIN_VERSION)
}

/// The program (see the module comment for what it must never use).
pub const PROGRAM: &str = r#"
def isdigit: . >= 48 and . <= 57;
def dg($c; $i; $n): $c[$i:$i+$n] as $s
  | if ($s|length) == $n and all($s[]; isdigit) then ($s|implode|tonumber) else null end;
def civil($y; $m; $d):
  (if $m <= 2 then $y - 1 else $y end) as $yy
  | ($yy / 400 | floor) as $era | ($yy - $era * 400) as $yoe | (($m + 9) % 12) as $mp
  | (((153 * $mp + 2) / 5 | floor) + $d - 1) as $doy
  | ($yoe * 365 + ($yoe / 4 | floor) - ($yoe / 100 | floor) + $doy) as $doe
  | $era * 146097 + $doe - 719468;
def epochms:
  if isinfinite or isnan or . < 0 then null
  elif . > 1e15 then (. / 1000 | round) elif . > 1e12 then round else (. * 1000 | round) end;
def lead($c; $i): [ $c[$i:] | to_entries[] | select((.value|isdigit|not)) | .key ] | .[0] // ($c[$i:]|length);
def ptime($tk): . as $c
  | reduce $tk[] as $k ({i: 0, Y: 1970, m: 1, d: 1, H: 0, M: 0, S: 0, ms: 0, off: 0, t: null};
      if . == null or .t != null then . else .i as $i
      | if $k == "%Y" then dg($c; $i; 4) as $v | if $v == null then null else .Y = $v | .i += 4 end
        elif $k == "%m" then dg($c; $i; 2) as $v | if $v == null then null else .m = $v | .i += 2 end
        elif $k == "%d" then dg($c; $i; 2) as $v | if $v == null then null else .d = $v | .i += 2 end
        elif $k == "%H" then dg($c; $i; 2) as $v | if $v == null then null else .H = $v | .i += 2 end
        elif $k == "%M" then dg($c; $i; 2) as $v | if $v == null then null else .M = $v | .i += 2 end
        elif $k == "%S" then dg($c; $i; 2) as $v | if $v == null then null else .S = $v | .i += 2 end
        elif $k == "%e" then (if $c[$i] == 32 then dg($c; $i + 1; 1) else dg($c; $i; 2) end) as $v
          | if $v == null then null else .d = $v | .i += 2 end
        elif $k == "%b" then
          ($c[$i:$i+3] | implode | ascii_downcase) as $s
          | ([ ["jan","feb","mar","apr","may","jun","jul","aug","sep","oct","nov","dec"] | to_entries[]
               | select(.value == $s) | .key ] | .[0]) as $v
          | if $v == null then null else .m = $v + 1 | .i += 3 end
        elif $k == "%f" then
          if $c[$i] == 46 or $c[$i] == 44 then
            ([ lead($c; $i + 1), 9 ] | min) as $n
            | if $n == 0 then . else dg($c; $i + 1; $n) as $f
              | .ms = (if $n == 1 then $f * 100 elif $n == 2 then $f * 10
                       else ($f / ([1, 10, 100, 1000, 10000, 100000, 1000000][$n - 3]) | floor) end)
              | .i += 1 + $n end
          else . end
        elif $k == "%z" then
          if $c[$i] == 90 or $c[$i] == 122 then .i += 1
          elif $c[$i] == 43 or $c[$i] == 45 then
            (if $c[$i] == 45 then -1 else 1 end) as $sg | dg($c; $i + 1; 2) as $hh
            | if $hh == null then null
              elif $c[$i+3] == 58 then dg($c; $i + 4; 2) as $mm
                | if $mm == null then null else .off = $sg * ($hh * 60 + $mm) | .i += 6 end
              else dg($c; $i + 3; 2) as $mm
                | if $mm == null then .off = $sg * $hh * 60 | .i += 3 else .off = $sg * ($hh * 60 + $mm) | .i += 5 end
              end
          else . end
        elif $k == "%s" then
          ([ $c[$i:] | to_entries[] | select((.value|isdigit|not) and .value != 46) | .key ] | .[0]
            // ($c[$i:]|length)) as $n
          | ([ $c[$i:$i+$n] | implode | tonumber? ] | .[0]) as $v
          | if $v == null then null else ($v | epochms) as $t | if $t == null then null else .t = $t | .i += $n end end
        elif ($c[$i:$i+1] | implode) == $k then .i += 1
        else null end
      end)
  | if . == null then null
    elif .t != null then {t: .t, i: .i}
    elif .m < 1 or .m > 12 or .d < 1 or .d > 31 or .H > 23 or .M > 59 or .S > 60 then null
    else {t: ((civil(.Y; .m; .d) * 86400 + .H * 3600 + .M * 60 + .S - .off * 60) * 1000 + .ms), i: .i} end;
def isnum: . as $c | ($c|length) as $n | (if $n > 0 and $c[0] == 45 then 1 else 0 end) as $s | ($n - $s) as $m
  | $n <= 15 and $m > 0
    and all($c[$s:][]; isdigit or . == 46)
    and ([ $c[$s:][] | select(. == 46) ] | length) <= 1
    and $c[$s] != 46 and $c[$n-1] != 46
    and ($c[$s] != 48 or $m == 1 or $c[$s+1] == 46);
def val: if . == [45] then null elif isnum then (implode | tonumber) else implode end;
def cap: if type == "string" and length > 2000 then .[0:2000] + "…" else . end;
def flat: reduce to_entries[] as $e ({};
  if ($e.value|type) == "object" and ($e.value|length) > 0
  then . + ($e.value | flat | with_entries(.key = $e.key + "." + .key))
  else .[$e.key] = $e.value end);
def unesc: reduce .[] as $ch ({o: [], e: false};
  if .e then .o += [$ch] | .e = false elif $ch == 92 then .e = true else .o += [$ch] end) | .o;
def qend($c; $i): first(foreach range($i; $c|length) as $j ({e: false, h: null};
    if .e then .e = false | .h = null elif $c[$j] == 92 then .e = true | .h = null
    elif $c[$j] == 34 then .h = $j else .h = null end;
    select(.h != null) | .h)) // null;
def logfmt: . as $c
  | reduce range(0; $c|length) as $i ({s: 0, k: [], v: [], e: false, n: 0, o: {}};
      $c[$i] as $ch | ($ch == 32 or $ch == 9) as $sp
      | if .s == 0 then (if $sp then . else .s = 1 | .k = [$ch] end)
        elif .s == 1 then
          if $ch == 61 then .s = 2 | .v = [] | .n += 1
          elif $sp then .o[.k|implode] = true | .s = 0
          else .k += [$ch] end
        elif .s == 2 then
          if $ch == 34 then .s = 3
          elif $sp then .o[.k|implode] = "" | .s = 0
          else .v = [$ch] | .s = 4 end
        elif .s == 3 then
          if .e then .v += [if $ch == 110 then 10 elif $ch == 116 then 9 else $ch end] | .e = false
          elif $ch == 92 then .e = true
          elif $ch == 34 then .o[.k|implode] = (.v|implode) | .s = 0
          else .v += [$ch] end
        else (if $sp then .o[.k|implode] = (.v|val) | .s = 0 else .v += [$ch] end) end)
  | if .s == 3 or .n == 0 then null
    elif .s == 1 then .o[.k|implode] = true | .o
    elif .s == 2 then .o[.k|implode] = "" | .o
    elif .s == 4 then .o[.k|implode] = (.v|val) | .o
    else .o end;
def csv($d): . as $c
  | reduce range(0; $c|length) as $i ({vs: [], v: [], q: false, aq: false, skip: false};
      if .skip then .skip = false
      elif .q then
        if $c[$i] == 34 then (if $c[$i+1] == 34 then .v += [34] | .skip = true else .q = false | .aq = true end)
        else .v += [$c[$i]] end
      elif $c[$i] == $d then .vs += [.v] | .v = [] | .aq = false
      elif $c[$i] == 34 and (.v|length) == 0 and (.aq|not) then .q = true
      else .v += [$c[$i]] end)
  | if .q then null else .vs + [.v] end;
def pattern($pc): . as $c | ($c|length) as $n
  | reduce range(0; $pc|length) as $k ({i: 0, o: {}};
      if . == null then null else $pc[$k] as $p
      | if $p.lit != null then
          if $c[.i:.i + ($p.lit|length)] == $p.lit then .i += ($p.lit|length) else null end
        elif $p.k == "quoted" then
          if $c[.i] == 34 then qend($c; .i + 1) as $e
            | if $e == null then null else .o[$p.f] = ($c[.i + 1:$e] | unesc | implode | if . == "-" then "" else . end)
              | .i = $e + 1 end
          elif $c[.i] == 45 then .o[$p.f] = "" | .i += 1
          else null end
        else ($pc[$k + 1].lit) as $next
          | (if $next == null then $n - .i else ($c[.i:] | indices($next) | .[0]) end) as $len
          | if $len == null then null
            else $c[.i:.i + $len] as $v | .o[$p.f] = (if $p.k == "time" then ($v|implode) else ($v|val) end)
              | .i += $len end
        end end)
  | if . == null or .i != $n then null else .o end;
def rtime($r):
  if $p.tf == null then null else $r[$p.tf] as $v
  | if ($v|type) == "number" then ($v | epochms)
    elif ($v|type) == "string" and $p.tt != null then
      ($v | explode) as $vc | ($vc | ptime($p.tt)) as $x
      | if $x != null and $x.i == ($vc|length) then $x.t else null end
    else null end end;
def parse($line):
  if $p.format == "text" then
    {r: {line: $line}, t: (if $p.tt == null then null else ($line | explode | ptime($p.tt)) as $x
      | if $x == null then null else $x.t end end)}
  else
    (if $p.format == "json" then (try ($line | fromjson) catch null) | if type == "object" then flat else null end
     elif $p.format == "logfmt" then $line | explode | logfmt
     elif $p.format == "csv" then ($line | explode | csv($p.delim)) as $vs
       | if $vs == null then null
         else reduce range(0; [($p.columns|length), ($vs|length)] | min) as $k ({}; .[$p.columns[$k]] = ($vs[$k] | val)) end
     else $line | explode | pattern($p.pieces) end) as $r
    | if $r == null then null else {r: $r, t: rtime($r)} end
  end;
def str: if type == "string" then . elif . == null then "" else tojson end;
def eqv($a; $b): if ($a|type) == "number" and ($b|type) == "number" then $a == $b else ($a|str) == ($b|str) end;
def ip4: split(".")
  | if length == 4 and all(.[]; length > 0 and length <= 3 and all(explode[]; isdigit) and (length == 1 or (explode[0] != 48)))
    then map(tonumber) | if all(.[]; . <= 255) then .[0] * 16777216 + .[1] * 65536 + .[2] * 256 + .[3] else null end
    else null end;
def cond($r; $c): $r[$c.f] as $a | $c.v as $b
  | if $c.op == "eq" then eqv($a; $b)
    elif $c.op == "ne" then eqv($a; $b) | not
    elif $c.op == "contains" then ($a|str|ascii_downcase) | contains($b|str|ascii_downcase)
    elif $c.op == "notcontains" then ($a|str|ascii_downcase) | contains($b|str|ascii_downcase) | not
    elif $c.op == "prefix" then ($a|str) | startswith($b|str)
    elif $c.op == "in" then any($b[]; eqv($a; .))
    elif $c.op == "cidr" then ($a | if type == "string" then ip4 else null end) as $x
      | $x != null and $x >= $c.lo and $x <= $c.hi
    elif (($a|type) == "number" and ($b|type) == "number") or (($a|type) == "string" and ($b|type) == "string") then
      if $c.op == "lt" then $a < $b elif $c.op == "le" then $a <= $b elif $c.op == "gt" then $a > $b else $a >= $b end
    else false end;
def window($t):
  if $p.from == null and $p.to == null then true
  elif $t == null then false
  else ($p.from == null or $t >= $p.from) and ($p.to == null or $t < $p.to) end;
reduce (inputs | if endswith("\r") then .[:-1] else . end) as $line (
  {scanned: 0, parsed: 0, unparsed: 0, matched: 0, first: null, last: null, rows: [], g: {}, gn: 0, over: 0,
   capped: false, samples: []};
  .scanned += 1
  | if ($line|length) == 0 then .
    elif $p.text != null and (($line|ascii_downcase) | contains($p.text) | not) then .
    elif $p.header != null and $line == $p.header then .
    else parse($line) as $x
    | if $x == null then .unparsed += 1 | if (.samples|length) < 2 then .samples += [$line[0:300]] else . end
      else .parsed += 1 | $x.r as $r | $x.t as $t
      | if (window($t) and all($p.conds[]; cond($r; .))|not) then .
        else .matched += 1
        | if $t == null then . else .first = ([.first // $t, $t] | min) | .last = ([.last // $t, $t] | max) end
        | if $p.mode == "rows" then
            .rows += [{t: $t, r: ($r | if $p.fields == null then . else with_entries(select(.key as $f | any($p.fields[]; . == $f))) end
                                   | map_values(cap))}]
            | if (.rows|length) > 2 * $p.limit then .rows = (.rows | if $p.by_time then sort_by(.t) else . end)[-$p.limit:]
              else . end
          else
            ([ (if $p.bucket == null then empty elif $t == null then null else ($t / $p.bucket | floor) * $p.bucket end),
               ($p.group[] as $f | $r[$f] | cap) ]) as $k
            | ($k|tojson) as $ks
            | if .g[$ks] == null and .gn >= $p.max_groups then .over += 1 | .capped = true
              else (if .g[$ks] == null then .gn += 1 | .g[$ks] = {k: $k, n: 0, s: 0, c: 0, mn: null, mx: null} else . end)
                | .g[$ks].n += 1
                | (if $p.mf == null then null else $r[$p.mf] end) as $v
                | if ($v|type) == "number" then
                    .g[$ks] |= (.s += $v | .c += 1
                      | .mn = (if .mn == null or $v < .mn then $v else .mn end)
                      | .mx = (if .mx == null or $v > .mx then $v else .mx end))
                  else . end
              end
          end
        end
      end
    end)
| ([ .g[] | {k, n, v: (if $p.metric == "count" then .n elif .c == 0 then null elif $p.metric == "sum" then .s
                     elif $p.metric == "avg" then .s / .c elif $p.metric == "min" then .mn else .mx end)} ]
   | if $p.order == "key" then sort_by(.k) else sort_by([-(.v // -1.7976931348623157e308), (.k|tojson)]) end) as $all
| {scanned, parsed, unparsed, matched, first, last, capped, samples,
   rows: (if $p.mode == "rows" then (.rows | if $p.by_time then sort_by(.t) else . end)[-$p.limit:] else [] end),
   groups: $all[0:$p.top],
   other: (([ $all[$p.top:][] | .n ] | add // 0) + .over)}
"#;

fn tokens(layout: &TimeLayout) -> Value {
    Value::Array(
        layout
            .tokens()
            .iter()
            .map(|t| {
                Value::String(match t {
                    TimeToken::Year => "%Y".into(),
                    TimeToken::Month => "%m".into(),
                    TimeToken::MonthName => "%b".into(),
                    TimeToken::Day => "%d".into(),
                    TimeToken::DaySpace => "%e".into(),
                    TimeToken::Hour => "%H".into(),
                    TimeToken::Minute => "%M".into(),
                    TimeToken::Second => "%S".into(),
                    TimeToken::Fraction => "%f".into(),
                    TimeToken::Zone => "%z".into(),
                    TimeToken::Epoch => "%s".into(),
                    TimeToken::Lit(c) => c.to_string(),
                })
            })
            .collect(),
    )
}

fn code_points(text: &str) -> Value {
    Value::Array(text.chars().map(|c| Value::from(u32::from(c))).collect())
}

/// The `$p` argument of one request.
pub fn params(parser: &LineParser, request: &Request) -> Value {
    let q = &request.query;
    let mut p = json!({
        "format": "json", "pieces": [], "columns": [], "delim": 44, "header": parser.header,
        "tf": parser.time_field,
        "tt": parser.time_layout.as_ref().map(tokens),
        "text": q.text(), "conds": q.conditions.iter().map(crate::query::Condition::to_jq).collect::<Vec<_>>(),
        "from": q.from, "to": q.to,
        "mode": "rows", "limit": 1, "fields": null, "by_time": false,
        "group": [], "bucket": null, "metric": "count", "mf": null, "top": 1, "max_groups": 1, "order": "value",
    });
    match &parser.shape {
        Shape::Json => {}
        Shape::Logfmt => p["format"] = json!("logfmt"),
        Shape::Text => {
            p["format"] = json!("text");
            p["tf"] = Value::Null;
        }
        Shape::Csv { delimiter, columns } => {
            p["format"] = json!("csv");
            p["delim"] = json!(u32::from(*delimiter));
            p["columns"] = json!(columns);
        }
        Shape::Pattern(pattern) => {
            p["format"] = json!("pattern");
            p["pieces"] = Value::Array(
                pattern
                    .pieces()
                    .iter()
                    .map(|piece| match piece {
                        Piece::Lit(l) => json!({"lit": code_points(l)}),
                        Piece::Field { name, kind } => json!({"f": name, "k": match kind {
                            FieldKind::Plain => "plain",
                            FieldKind::Quoted => "quoted",
                            FieldKind::Time(_) => "time",
                        }}),
                    })
                    .collect(),
            );
        }
    }
    match &request.mode {
        Mode::Rows { limit, fields, by_time } => {
            p["limit"] = json!(limit);
            p["fields"] = json!(fields);
            p["by_time"] = json!(by_time);
        }
        Mode::Aggregate(a) => {
            p["mode"] = json!("agg");
            p["group"] = json!(a.group);
            p["bucket"] = json!(a.bucket.map(crate::eval::Bucket::millis));
            p["metric"] = json!(a.metric.code());
            p["mf"] = json!(a.metric.field());
            p["top"] = json!(a.top);
            p["max_groups"] = json!(a.max_groups);
            p["order"] = json!(if a.order == Order::Key { "key" } else { "value" });
            if a.metric == Metric::Count {
                p["mf"] = Value::Null;
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_stays_plain() {
        for word in [
            "env",
            "$ENV",
            "input_filename",
            "include",
            "import",
            "test(",
            "match(",
            "capture(",
            "sub(",
            "splits(",
            "scan(",
            "-s",
            "$__",
            "debug",
            "stderr",
            "input_line",
            "getpath",
            "halt",
        ] {
            assert!(!PROGRAM.contains(word), "{word}");
        }
    }

    #[test]
    fn versions() {
        assert!(version_ok("jq-1.6"));
        assert!(version_ok("jq-1.7.1\n"));
        assert!(!version_ok("jq-1.5"));
        assert!(!version_ok("jq version 1.4"));
        assert!(!version_ok("command not found"));
    }
}
