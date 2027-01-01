use super::date;
use super::functions::FUNCTIONS;
use super::*;

/// Noon on Monday, 21 December 2026.
fn now() -> f64 {
    date::serial(2026, 12, 21) + 0.5
}

fn pos(a1: &str) -> Pos {
    parse::references(&format!("={a1}"))[0].0.rect().min
}

fn rect(a1: &str) -> Rect {
    parse::references(&format!("={a1}"))[0].0.rect()
}

fn sheet(cells: &[(&str, &str)]) -> Sheet {
    let mut s = Sheet::default();
    for (p, input) in cells {
        s.enter(pos(p), input);
    }
    s
}

fn calc(s: &Sheet) -> Calc {
    let mut c = Calc::default();
    c.run(s, now());
    c
}

fn shown(s: &Sheet, p: &str) -> String {
    calc(s).display(s, pos(p))
}

/// What a formula shows on its own, or beside a small table of data.
fn show(formula: &str) -> String {
    let s = sheet(&[
        ("A1", "Fruit"),
        ("B1", "Qty"),
        ("C1", "Price"),
        ("A2", "Apple"),
        ("B2", "3"),
        ("C2", "1.5"),
        ("A3", "Pear"),
        ("B3", "10"),
        ("C3", "2"),
        ("A4", "Apricot"),
        ("B4", "7"),
        ("C4", "0.25"),
        ("A5", "Plum"),
        ("C5", "4"),
        ("Z1", formula),
    ]);
    shown(&s, "Z1")
}

fn check(cases: &[(&str, &str)]) {
    let wrong: Vec<_> = cases
        .iter()
        .map(|(f, want)| (*f, *want, show(f)))
        .filter(|(_, want, got)| want != got)
        .collect();
    assert!(wrong.is_empty(), "(formula, expected, got): {wrong:#?}");
}

#[test]
fn spark_keeps_the_numbers_and_reads_as_blocks_in_text() {
    // Text and blanks in the range are left out, and errors come through.
    check(&[
        ("=SPARK(B1:B5)", "▁█▅"),
        ("=SPARK(A1:A5)", ""),
        ("=SPARK(2,2)", "▅▅"),
        ("=SPARK(B2:C2,1/0)", "#DIV/0!"),
        ("=SPARK(B2:B4)+1", "#VALUE!"),
        ("=IF(B2>1,SPARK(C2:C4),0)", "▆█▁"),
    ]);
    // A long run is thinned without losing its one spike or where it ends.
    let mut s = sheet(&[("B1", "=SPARK(A:A)")]);
    for r in 0..5000 {
        let n = match r {
            2503 => "90",
            4999 => "45",
            _ => "0",
        };
        s.enter(Pos::new(0, r), n);
    }
    let Value::Spark(ns) = calc(&s).value(pos("B1")) else {
        panic!("not a line");
    };
    assert!(ns.len() < 250 && ns.contains(&90.0), "{}", ns.len());
    assert_eq!(ns.last(), Some(&45.0));
}

#[test]
fn operators_follow_spreadsheet_precedence() {
    check(&[
        ("=1+2*3", "7"),
        ("=(1+2)*3", "9"),
        ("=-2^2", "4"),
        ("=2^3^2", "64"),
        ("=2^-1", "0.5"),
        ("=10-4-3", "3"),
        ("=50%*8", "4"),
        ("=1+2&3+4", "37"),
        ("=1&2=\"12\"", "TRUE"),
        ("=0.1+0.2=0.3", "TRUE"),
        ("=0.1+0.2", "0.3"),
        ("=\"a\"=\"A\"", "TRUE"),
        ("=\"say \"\"hi\"\"\"", "say \"hi\""),
        ("=1/3", "0.3333333333"),
        ("=B2<>B3", "TRUE"),
        ("=\"5\"+1", "6"),
    ]);
}

#[test]
fn errors_name_what_went_wrong() {
    check(&[
        ("=1/0", "#DIV/0!"),
        ("=A2+1", "#VALUE!"),
        ("=NOPE(1)", "#NAME?"),
        ("=nope", "#NAME?"),
        ("=SQRT(-1)", "#NUM!"),
        ("=1E400", "#NUM!"),
        ("=VLOOKUP(1,B1:C4,1E20)", "#NUM!"),
        ("=1+", "#ERROR!"),
        ("=SUM(1,2", "#ERROR!"),
        ("=SUM(1/0,2)", "#DIV/0!"),
        ("=IFERROR(1/0,\"none\")", "none"),
        ("=VLOOKUP(\"Kiwi\",A2:C5,2,FALSE)", "#N/A"),
        ("=VLOOKUP(\"Pear\",A2:C5,4,FALSE)", "#REF!"),
        ("=AVERAGE(D1:D9)", "#DIV/0!"),
    ]);
}

#[test]
fn functions_match_known_results() {
    check(&[
        ("=SUM(B2:B5)", "20"),
        ("=SUM(B:B)", "20"),
        ("=SUM(A1:B5,TRUE,\"2\")", "23"),
        ("=PRODUCT(B5:B8)", "0"),
        ("=MIN(B2:B5)", "3"),
        ("=MAX(B2:B5,1/0)", "#DIV/0!"),
        ("=sum(b2:b4, 5)", "25"),
        ("=AVERAGE(B2:B5)", "6.666666667"),
        ("=COUNT(A1:C5)", "7"),
        ("=COUNTA(A1:C5)", "14"),
        ("=COUNTBLANK(A1:C5)", "1"),
        ("=MEDIAN(C2:C5)", "1.75"),
        ("=MODE(1,2,2,3,3)", "2"),
        ("=MODE(3,2,2,3)", "3"),
        ("=MODE(-0,0,1)", "0"),
        ("=MODE(1,2,3)", "#N/A"),
        ("=STDEV(2,4,4,4,5,5,7,9)", "2.138089935"),
        ("=LARGE(C2:C5,2)", "2"),
        ("=SMALL(C2:C5,2)", "1.5"),
        ("=RANK(7,B2:B5)", "2"),
        ("=SUMPRODUCT(B2:B5,C2:C5)", "26.25"),
        ("=COUNTIF(A2:A5,\"ap*\")", "2"),
        ("=COUNTIF(B2:B5,\">=7\")", "2"),
        ("=COUNTIF(B2:B5,\"\")", "1"),
        ("=SUMIF(A2:A5,\"Pear\",C2:C5)", "2"),
        ("=SUMIF(B2:B5,\">3\")", "17"),
        ("=SUMIFS(B2:B5,A2:A5,\"a*\",C2:C5,\"<1\")", "7"),
        ("=AVERAGEIF(B2:B5,\">3\",C2:C5)", "1.125"),
        ("=MAXIFS(C2:C5,B2:B5,\"<8\")", "1.5"),
        ("=ROUND(1.005,2)", "1.01"),
        ("=ROUND(-1.005,2)", "-1.01"),
        ("=ROUND((0.3-0.2)*0.15,2)", "0.02"),
        ("=ROUND((1.2-1.1)*0.15,2)", "0.02"),
        ("=ROUND((SUM(1.1,0.1)-1.3)*0.15,2)", "-0.02"),
        ("=ROUND((AVERAGE(1.09,1.1,1.11)-1)*0.15,2)", "0.02"),
        ("=ROUND((1-AVERAGE(1.09,1.1,1.11))*0.15,2)", "-0.02"),
        ("=ROUND(0.00499999999999999,2)", "0"),
        ("=FLOOR(1-0.9,0.1)", "0.1"),
        ("=FLOOR(0.0999999999999999,0.1)", "0"),
        ("=INT(4.1-3.1)", "1"),
        ("=INT(3.3-SUM(2.2,0.1))", "1"),
        ("=INT(0.999999999999999)", "0"),
        ("=ROUND(500000000000000,0)-500000000000000", "0"),
        ("=ROUNDUP(1E-10,0)", "1"),
        ("=INT(-1E-10)", "-1"),
        ("=INT(0.9999999999)", "0"),
        ("=ROUND(-2.5,0)", "-3"),
        ("=ROUND(1234.5,-2)", "1200"),
        ("=ROUNDUP(3.141,2)", "3.15"),
        ("=ROUNDDOWN(-3.149,2)", "-3.14"),
        ("=ROUNDUP(1.1*3,1)", "3.3"),
        ("=CEILING(7,5)", "10"),
        ("=FLOOR(0.3,0.1)", "0.3"),
        ("=INT(-1.5)", "-2"),
        ("=MOD(-3,5)", "2"),
        ("=LOG10(1000)", "3"),
        ("=LOG(8,2)", "3"),
        ("=IF(B2>2,\"yes\",\"no\")", "yes"),
        ("=IF(B2>5,1)", "FALSE"),
        ("=IF(TRUE,,2)", "0"),
        ("=IFS(B2>5,\"a\",B2>1,\"b\")", "b"),
        ("=SWITCH(B2,1,\"x\",3,\"y\",\"z\")", "y"),
        ("=AND(B2>1,B3>1)", "TRUE"),
        ("=OR(B2>5,NOT(TRUE))", "FALSE"),
        ("=ISBLANK(B5)", "TRUE"),
        ("=VLOOKUP(\"pear\",A2:C5,3,FALSE)", "2"),
        ("=HLOOKUP(\"Qty\",A1:C5,3,FALSE)", "10"),
        ("=XLOOKUP(\"Plum\",A2:A5,C2:C5)", "4"),
        ("=XLOOKUP(\"Kiwi\",A2:A5,C2:C5,\"?\")", "?"),
        ("=INDEX(A2:C5,2,3)", "2"),
        ("=INDEX(C2:C5,MATCH(\"Apricot\",A2:A5,0))", "0.25"),
        ("=CHOOSE(2,\"a\",\"b\")", "b"),
        ("=ROW(B7)", "7"),
        ("=COLUMN()", "26"),
        ("=ROWS(A2:C5)*COLUMNS(A2:C5)", "12"),
        ("=CONCAT(A2,\" \",B2)", "Apple 3"),
        ("=TEXTJOIN(\", \",TRUE,A2:A5)", "Apple, Pear, Apricot, Plum"),
        ("=LEFT(A2,2)&RIGHT(A2,1)", "Ape"),
        ("=MID(\"abcdef\",2,3)", "bcd"),
        ("=LEN(\"café\")", "4"),
        ("=PROPER(\"o'neil and SONS\")", "O'Neil And Sons"),
        ("=TRIM(\"  a   b \")", "a b"),
        ("=SUBSTITUTE(\"a-b-c\",\"-\",\"+\")", "a+b+c"),
        ("=FIND(\"P\",\"apPle\")", "3"),
        ("=SEARCH(\"P\",\"apPle\",3)", "3"),
        ("=TEXT(1234.5,\"$#,##0.00\")", "$1,234.50"),
        ("=TEXT(0.256,\"0.0%\")", "25.6%"),
        ("=TEXT(7,\"000\")", "007"),
        (
            "=TEXT(DATE(2026,3,9),\"dddd, mmmm d, yyyy\")",
            "Monday, March 9, 2026",
        ),
        ("=REPT(\"ab\",3)", "ababab"),
        ("=REPT(\"ab\",99999999)", "#VALUE!"),
    ]);
}

#[test]
fn repeated_lookups_observe_only_the_prefix_through_the_first_match() {
    let mut s = sheet(&[
        ("A1", "Kiwi"),
        ("A2", "=TODAY()"),
        ("A3", "Pear"),
        ("A4", "=NOW()"),
        ("A5", "KIWI"),
        ("B1", "10"),
        ("B5", "50"),
        ("D1", "=XLOOKUP(\"kiwi\",A:A,B:B)"),
        ("D2", "=MATCH(\"pear\",A1:A64,0)"),
        ("D3", "=VLOOKUP(\"K*\",A1:B64,2,FALSE)"),
    ]);
    // Earlier misses read both clocks. The wildcard in D3 still scans this range.
    for row in 0..64 {
        s.enter(Pos::new(2, row), "=MATCH(\"missing\",A1:A64,0)");
    }
    let mut c = calc(&s);
    assert_eq!(c.clock_range(pos("C64")).unwrap().count(), 1);
    assert_eq!(c.value(pos("D1")), Value::Num(10.0));
    assert_eq!(c.clock_range(pos("D1")), None);
    assert_eq!(c.value(pos("D2")), Value::Num(3.0));
    assert_eq!(c.clock_range(pos("D2")).unwrap().count(), 86_400);
    assert_eq!(c.value(pos("D3")), Value::Num(10.0));
    assert_eq!(c.clock_range(pos("D3")), None);

    s.enter(pos("A1"), "Apple");
    c.run(&s, now());
    assert_eq!(c.value(pos("D1")), Value::Num(50.0));
    assert_eq!(c.clock_range(pos("D1")).unwrap().count(), 1);
}

#[test]
fn repeated_numeric_lookups_choose_the_first_match_in_sheet_order() {
    let mut s = sheet(&[
        ("A1", "1.0000000000000016"),
        ("B1", "1.0000000000000009"),
        ("C1", "1"),
        ("A2", "first"),
        ("B2", "second"),
        ("BL1", "7"),
    ]);
    for row in 0..64 {
        s.enter(Pos::new(0, row + 2), "=MATCH(8,A1:BL1,0)");
    }
    // A and B compare equal, as do B and C. A and C differ.
    for (addr, key) in [("B3", "B1"), ("B4", "C1")] {
        s.enter(pos(addr), &format!("=HLOOKUP({key},A1:BL2,2,FALSE)"));
    }
    let c = calc(&s);
    assert_eq!(c.display(&s, pos("B3")), "first");
    assert_eq!(c.display(&s, pos("B4")), "second");
}

#[test]
fn conditional_totals_include_blanks_outside_the_used_area() {
    check(&[
        ("=COUNTIF(A2:A10,\"\")", "5"),
        ("=COUNTIF(B:B,\"\")", "99996"),
        ("=COUNTIFS(A1:A10,\"\",B1:B10,\"\")", "5"),
        ("=COUNTIFS(D2:D10,\"\",B1:B9,\"<>3\")", "8"),
        ("=SUMIF(D90:D93,\"\",B2:B5)", "20"),
        ("=SUMIFS(C2:C3,B2:B4,7)", "#VALUE!"),
        ("=AVERAGEIFS(B2:C3,B2:B5,7)", "#VALUE!"),
    ]);
    let s = sheet(&[("A1", "=\"\""), ("B1", "=COUNTIF(A1:A3,\"\")")]);
    assert_eq!(shown(&s, "B1"), "3");
    let s = sheet(&[
        ("A1", "=SUMIF(D90:D91,\"\",B1)"),
        ("B1", "5"),
        ("B2", "=2*3"),
    ]);
    assert_eq!(shown(&s, "A1"), "11");
}

#[test]
fn dates_are_serial_numbers() {
    assert_eq!(
        date::serial(1900, 3, 1),
        61.0,
        "the serial Excel and Sheets agree on"
    );
    assert_eq!(date::serial(2024, 2, 29), 45351.0);
    check(&[
        ("=TODAY()", "Dec 21, 2026"),
        ("=NOW()", "Dec 21, 2026 12:00 PM"),
        ("=DATE(2024,2,29)", "Feb 29, 2024"),
        ("=DATE(2025,14,1)", "Feb 1, 2026"),
        ("=EDATE(DATE(2024,1,31),1)", "Feb 29, 2024"),
        ("=EOMONTH(DATE(2023,1,15),1)", "Feb 28, 2023"),
        ("=DATE(2026,12,25)-TODAY()", "4"),
        ("=TODAY()+4", "Dec 25, 2026"),
        ("=TODAY()+1/24", "Dec 21, 2026 1:00 AM"),
        ("=HOUR(TODAY()+1/24)", "1"),
        ("=MINUTE(TODAY()+1/24)", "0"),
        ("=WEEKDAY(-1E30)", "#NUM!"),
        ("=WEEKDAY(TODAY())", "2"),
        ("=WEEKDAY(TODAY(),2)", "1"),
        ("=NETWORKDAYS(DATE(2026,12,21),DATE(2027,1,3))", "10"),
        ("=NETWORKDAYS(DATE(2026,12,19),DATE(2026,12,21))", "1"),
        ("=YEAR(TODAY())*100+MONTH(TODAY())", "202612"),
    ]);
}

#[test]
fn joins_keep_requested_blanks_and_limit_the_finished_text() {
    check(&[
        ("=TEXTJOIN(\",\",FALSE,B2:B5)", "3,10,7,"),
        ("=TEXTJOIN(\":\",FALSE,D1:D3)", "::"),
        ("=TEXTJOIN(\"-\",FALSE,B4:C5)", "7-0.25--4"),
        ("=TEXTJOIN(\"-\",TRUE,B4:C5)", "7-0.25-4"),
        ("=TEXTJOIN(\"-\",FALSE,D:D)", "#VALUE!"),
        ("=LEN(REPT(\"x\",16384)&REPT(\"y\",16384))", "32768"),
        ("=REPT(\"x\",16384)&REPT(\"y\",16385)", "#VALUE!"),
        ("=LEN(SUBSTITUTE(REPT(\"a\",20000),\"a\",\"b\"))", "20000"),
    ]);
}

#[test]
fn loan_functions_match_published_figures() {
    // A 30-year, $400,000 mortgage at 6.5%.
    check(&[
        ("=PMT(6.5%/12,360,400000)", "-$2,528.27"),
        ("=PMT(0,10,1000)", "-$100.00"),
        ("=FV(5%,10,-100)", "$1,257.79"),
        ("=PV(5%,10,-100)", "$772.17"),
        ("=NPV(10%,-10000,3000,4200,6800)", "$1,188.44"),
    ]);
}

#[test]
fn every_listed_function_is_implemented() {
    assert!(
        FUNCTIONS.windows(2).all(|w| w[0].name < w[1].name),
        "autocomplete lists are in order"
    );
    let missing: Vec<_> = FUNCTIONS
        .iter()
        .map(|f| f.name)
        .filter(|n| show(&format!("={n}(1,1,1)")) == "#NAME?")
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn typed_text_becomes_the_value_it_looks_like() {
    for (input, want) in [
        ("$1,200", "$1,200.00"),
        ("-$5.5", "-$5.50"),
        ("12.5%", "12.5%"),
        ("1,234.5", "1,234.5"),
        ("007", "7"),
        ("'007", "007"),
        ("1e3", "1000"),
        ("true", "TRUE"),
        ("2026-03-09", "Mar 9, 2026"),
        ("3/9/26", "Mar 9, 2026"),
        ("9 March 2026", "Mar 9, 2026"),
        ("2026-02-30", "2026-02-30"),
        ("1,2", "1,2"),
        ("1.2,3", "1.2,3"),
        ("1e1,2", "1e1,2"),
        ("inf", "inf"),
        ("555-1234", "555-1234"),
        ("12345678901", "12345678901"),
    ] {
        assert_eq!(
            shown(&sheet(&[("A1", input)]), "A1"),
            want,
            "typing {input:?}"
        );
    }
    let mut s = sheet(&[]);
    s.restyle(rect("A1"), |st| st.format = Format::Percent);
    s.enter(pos("A1"), "5");
    assert_eq!(
        shown(&s, "A1"),
        "5%",
        "a bare number in a percent cell is a percentage"
    );
    s.restyle(rect("B1"), |st| st.format = Format::Text);
    s.enter(pos("B1"), "00501");
    assert_eq!(
        shown(&s, "B1"),
        "00501",
        "a text cell keeps a zip code's zeros"
    );
}

#[test]
fn results_take_the_format_of_what_they_total() {
    let s = sheet(&[
        ("A1", "$10"),
        ("A2", "$30"),
        ("A3", "=SUM(A1:A2)"),
        ("A4", "=A3*10%"),
        ("A5", "=A1/A2"),
        ("A6", "=COUNT(A1:A2)"),
        ("B1", "2026-12-25"),
        ("B2", "=B1+7"),
        ("B3", "=B2-B1"),
    ]);
    assert_eq!(shown(&s, "A3"), "$40.00");
    assert_eq!(shown(&s, "A4"), "$4.00", "through another formula");
    assert_eq!(
        shown(&s, "A5"),
        "0.3333333333",
        "dollars over dollars is a ratio"
    );
    assert_eq!(shown(&s, "A6"), "2");
    assert_eq!(shown(&s, "B2"), "Jan 1, 2027");
    assert_eq!(shown(&s, "B3"), "7");
}

#[test]
fn a_conditional_result_takes_its_format_from_the_selected_value() {
    let shared = "=SUM(1/(2-ROW()),SWITCH(ROW(),1,TODAY(),0))";
    let mut s = sheet(&[
        ("A1", "1"),
        ("A2", "$12"),
        ("A3", "=TODAY()"),
        ("B1", "=IF(A1,1000,NOW())"),
        ("B2", "=ROUND(IF(A1,A2,A3),0)"),
        ("B3", "=IFERROR(7,A3)"),
        ("B4", "=CHOOSE(2,A3,A2)"),
        ("B5", "=IFS(FALSE,A3,TRUE,A2)"),
        ("B6", "=SWITCH(A1,1,A2,A3)"),
        ("B7", "=XLOOKUP(0,A1,A3,A2)"),
        ("C1", shared),
        ("C2", shared),
    ]);
    let mut c = calc(&s);
    // C2 stops at division by zero before choosing a branch.
    assert_eq!(c.values()[&pos("C1")].format, Format::Date);
    assert_eq!(c.values()[&pos("C2")].format, Format::Auto);
    assert_eq!(c.display(&s, pos("B1")), "1000");
    assert_eq!(c.display(&s, pos("B3")), "7");
    for p in ["B2", "B4", "B5", "B6", "B7"] {
        assert_eq!(c.display(&s, pos(p)), "$12.00", "{p}");
    }
    s.enter(pos("A1"), "0");
    c.run(&s, now());
    assert_eq!(c.display(&s, pos("B1")), "Dec 21, 2026 12:00 PM");
    for p in ["B2", "B6", "B7"] {
        assert_eq!(c.display(&s, pos(p)), "Dec 21, 2026", "{p}");
    }
}

#[test]
fn circular_formulas_say_so_and_others_still_compute() {
    let s = sheet(&[
        ("A1", "=B1"),
        ("B1", "=C1+1"),
        ("C1", "=A1"),
        ("D1", "=D1"),
        ("E1", "=F1+G1"),
        ("F1", "=G1"),
        ("G1", "2"),
    ]);
    for p in ["A1", "B1", "C1", "D1"] {
        assert_eq!(shown(&s, p), "#CIRC!", "{p}");
    }
    assert_eq!(shown(&s, "E1"), "4", "two paths to one cell is not a loop");
}

#[test]
fn a_very_long_chain_of_formulas_computes() {
    let mut s = Sheet::default();
    s.enter(Pos::new(0, 0), "1");
    // Entered so that evaluation meets the far end first.
    for r in 1..20_000 {
        s.enter(Pos::new(0, r), &format!("=A{r}+1"));
    }
    s.enter(Pos::new(1, 0), "=A20000");
    assert_eq!(calc(&s).value(Pos::new(1, 0)), Value::Num(20_000.0));
    let nested = format!("={}1{}", "(".repeat(5000), ")".repeat(5000));
    assert_eq!(show(&format!("=1{}", "%".repeat(5000))), "#ERROR!");
    let chain = "+1".repeat(150);
    assert_eq!(show(&format!("=(1{chain}){chain}")), "#ERROR!");
    assert_eq!(
        show(&nested),
        "#ERROR!",
        "absurd nesting is refused, not a crash"
    );
}

#[test]
fn copied_formulas_shift_only_relative_references() {
    let shift = |f: &str| parse::shift_input(f, 1, 2);
    assert_eq!(shift("=A1+$A1+A$1+$A$1"), "=B3+$A3+B$1+$A$1");
    assert_eq!(shift("=SUM(A1:B2, C:C, 3:3)"), "=SUM(B3:C4, D:D, 5:5)");
    assert_eq!(shift("=\"A1\"&LOG10(A1)"), "=\"A1\"&LOG10(B3)");
    assert_eq!(parse::shift_input("=A1+B5", -1, 0), "=#REF!+A5");
}

#[test]
fn formulas_follow_inserted_and_deleted_rows() {
    let base = sheet(&[
        ("A1", "1"),
        ("A2", "2"),
        ("A3", "3"),
        ("A4", "4"),
        ("C1", "=SUM(A1:A4)"),
        ("C2", "=A3"),
        ("C3", "=SUM($A$2:A3)"),
        ("C4", "=SUM(A:A)"),
    ]);
    let edited = |at, count| {
        let mut s = base.clone();
        s.splice(Splice {
            cols: false,
            at,
            count,
        });
        s
    };
    let s = edited(1, 2);
    assert_eq!(s.input(pos("C1")), "=SUM(A1:A6)");
    assert_eq!(s.input(pos("C4")), "=A5");
    assert_eq!(shown(&s, "C1"), "10");

    let s = edited(2, -1);
    assert_eq!(s.input(pos("C1")), "=SUM(A1:A3)");
    assert_eq!(s.input(pos("C2")), "=#REF!");
    assert_eq!(s.input(pos("C3")), "=SUM(A:A)", "row 4 moved up");
    assert_eq!(shown(&s, "C1"), "7");

    let s = edited(1, -2);
    assert_eq!(s.input(pos("C1")), "=SUM(A1:A2)");
    let mut s = base.clone();
    s.splice(Splice {
        cols: false,
        at: 0,
        count: -2,
    });
    assert_eq!(
        s.input(pos("C1")),
        "=SUM($A$1:A1)",
        "a range losing its first rows starts at the cut"
    );

    let mut s = base;
    s.set_width(2, 200.0);
    s.splice(Splice {
        cols: true,
        at: 0,
        count: 1,
    });
    assert_eq!(s.input(pos("D1")), "=SUM(B1:B4)");
    assert_eq!(s.width(3), 200.0);
}

#[test]
fn insertions_do_not_discard_edge_cells() {
    let mut s = sheet(&[("A1", "=Z100000+SUM(B2:B100000)"), ("ZZ100000", "keep")]);
    for cols in [true, false] {
        let edit = Splice {
            cols,
            at: 1,
            count: 1,
        };
        assert!(!s.splice(edit));
        assert_eq!(s.input(pos("ZZ100000")), "keep");
    }
    s.clear(rect("ZZ100000"));
    assert!(s.splice(Splice {
        cols: false,
        at: 1,
        count: 1
    }));
    assert_eq!(s.input(pos("A1")), "=#REF!+SUM(B3:B100000)");
}

#[test]
fn a_sparse_sort_moves_blanks_and_styles_with_their_rows() {
    let mut s = sheet(&[("A1", "2"), ("A2", "1"), ("E1", "=A1*2"), ("G1", "stay")]);
    s.restyle(rect("C2"), |st| st.bold = true);
    s.sort(rect("A1:F3"), 0, false, calc(&s).values());
    assert!(s.style(pos("C1")).bold && !s.style(pos("C2")).bold);
    assert_eq!(s.input(pos("E1")), "");
    assert_eq!(s.input(pos("E2")), "=A2*2");
    assert_eq!(s.input(pos("G1")), "stay");
    assert_eq!(s.cells().len(), 5);
}

#[test]
fn sorting_moves_whole_rows_and_leaves_headers_and_totals() {
    let mut s = sheet(&[
        ("A1", "Item"),
        ("B1", "Cost"),
        ("C1", "With tax"),
        ("A2", "Tent"),
        ("B2", "300"),
        ("C2", "=B2*2"),
        ("A3", "Stove"),
        ("B3", "45"),
        ("C3", "=B3*2"),
        ("A4", "Lamp"),
        ("B4", "120"),
        ("C4", "=B4*2"),
        ("A5", "Total"),
        ("B5", "=SUM(B2:B4)"),
    ]);
    s.header = true;
    let region = s.sort_region(pos("B3")).unwrap();
    assert_eq!(region, rect("A2:C4"));
    s.sort(region, 1, false, calc(&s).values());
    let col = |c: &str| {
        (2..=5)
            .map(|r| shown(&s, &format!("{c}{r}")))
            .collect::<Vec<_>>()
    };
    assert_eq!(col("A"), ["Stove", "Lamp", "Tent", "Total"]);
    assert_eq!(col("B"), ["45", "120", "300", "465"]);
    assert_eq!(col("C")[..3], ["90", "240", "600"]);
}

#[test]
fn filling_continues_sequences() {
    let filled = |cells: &[(&str, &str)], src: &str, dst: &str| {
        let mut s = sheet(cells);
        s.fill(rect(src), rect(dst));
        rect(dst)
            .iter()
            .map(|p| calc(&s).display(&s, p))
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert_eq!(filled(&[("A1", "5")], "A1", "A1:A3"), "5 5 5");
    assert_eq!(
        filled(&[("A1", "1"), ("A2", "3")], "A1:A2", "A1:A4"),
        "1 3 5 7"
    );
    assert_eq!(
        filled(&[("A3", "1"), ("A4", "3")], "A3:A4", "A1:A4"),
        "-3 -1 1 3",
        "upward"
    );
    assert_eq!(
        filled(&[("A1", "Week 9")], "A1", "A1:C1"),
        "Week 9 Week 10 Week 11"
    );
    assert_eq!(filled(&[("A1", "Nov")], "A1", "A1:C1"), "Nov Dec Jan");
    assert_eq!(
        filled(&[("A1", "2026-12-31")], "A1", "A1:A2"),
        "Dec 31, 2026 Jan 1, 2027"
    );
    assert_eq!(
        filled(&[("A1", "x"), ("A2", "y")], "A1:A2", "A1:A5"),
        "x y x y x"
    );
    assert_eq!(
        filled(&[("A1", "2"), ("A2", "3"), ("B1", "=A1*10")], "B1", "B1:B2"),
        "20 30"
    );
}

#[test]
fn delimited_text_round_trips() {
    let read = |text: &str, sep| {
        let mut rows: Vec<Vec<String>> = Vec::new();
        delimited::read(text, sep, pos("A1"), |p, input| {
            if p.col == 0 {
                rows.push(Vec::new());
            }
            rows[p.row as usize].push(input.to_string());
        })
        .unwrap();
        rows
    };
    let rows = vec![
        vec!["a".to_string(), "b,\"c\"".into()],
        vec!["line\nbreak".into(), String::new()],
    ];
    assert_eq!(read(&delimited::write(rows.clone(), ','), ','), rows);
    assert_eq!(read("1\t2\r\n3\t4\r\n", '\t'), [["1", "2"], ["3", "4"]]);
    assert_eq!(read("5\" pipe\tx", '\t'), [["5\" pipe", "x"]]);
    assert!(delimited::read("a,b", ',', pos("ZZ1"), |_, _| {}).is_none());
    assert!(delimited::read("a\nb", ',', pos("A100000"), |_, _| {}).is_none());
    assert!(delimited::read("a\r\n", ',', pos("ZZ100000"), |_, _| {}).is_some());
}

#[test]
fn column_names_round_trip() {
    for (i, name) in [
        (0, "A"),
        (25, "Z"),
        (26, "AA"),
        (51, "AZ"),
        (52, "BA"),
        (701, "ZZ"),
    ] {
        assert_eq!(col_name(i), name);
        assert_eq!(refs::col_index(name), Some(i));
    }
}

#[test]
fn used_follows_the_last_cell_in_each_direction() {
    let mut s = Sheet::default();
    for r in 0..4000 {
        s.enter(Pos::new(0, r), "1");
    }
    s.enter(pos("F8"), "x");
    s.restyle(rect("C5001"), |st| st.bold = true);
    assert_eq!(s.used(), (6, 5001));
    s.restyle(rect("C5001"), |st| st.bold = false);
    assert_eq!(s.used(), (6, 4000));
    s.clear(rect("F8"));
    assert_eq!(s.used(), (1, 4000));
    s.clear(rect("A1:A4000"));
    assert_eq!(s.used(), (0, 0));
}
