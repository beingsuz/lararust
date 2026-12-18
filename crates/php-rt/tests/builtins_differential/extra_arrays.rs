use crate::harness::{Case, by_ref, call};

fn each(name: &'static str, inputs: &[&str]) -> Vec<Case> {
    inputs.iter().map(|a| call(name, a)).collect()
}

pub fn cases() -> Vec<Case> {
    let mut out = Vec::new();
    out.extend(each("array_change_key_case", &[
        "['Aa' => 1, 'bB' => 2]", "['Aa' => 1, 'bB' => 2], CASE_UPPER", "['Aa' => 1, 'aa' => 2]", "['Aa' => 1, 'aa' => 2], CASE_UPPER", "[1, 2]", "[]", "['é' => 1, 'É' => 2], CASE_UPPER",
        "['a' => 1, 5 => 2, 'B' => 3], 1", "['a' => 1], 0", "['A' => 1], 5", "['A' => 1], 'x'", "5", "['AbC' => ['X' => 1]]", "['x' => 1, 'X' => 2, 'y' => 3]",
    ]));
    out.extend(each("array_diff_assoc", &[
        "['a' => 'green', 'b' => 'brown', 'c' => 'blue', 'red'], ['a' => 'green', 'yellow', 'red']", "[1, 2, 3], [1, 2, 3]", "[1, 2, 3], [3, 2, 1]", "[1, 2, 3], []", "[], [1]", "['1', 2], [1, '2']",
        "['a' => 1, 'b' => 2], ['a' => '1']", "['a' => null], ['a' => '']", "[1, 2, 3, 4], [1, 2], [3 => 4]", "[1], 5", "5, [1]", "['a' => 1], ['b' => 1]", "['a' => true], ['a' => 1]", "['a' => 1.0], ['a' => '1']",
        "[0 => 'a', 1 => 'b'], [1 => 'b']", "['x' => 'a'], ['x' => 'A']", "[[1]], [[2]]", "[1]",
    ]));
    out.extend(each("array_intersect_assoc", &[
        "['a' => 'green', 'b' => 'brown', 'c' => 'blue', 'red'], ['a' => 'green', 'b' => 'yellow', 'blue', 'red']", "[1, 2, 3], [1, 2, 3]", "[1, 2, 3], [3, 2, 1]", "[1, 2, 3], []", "[], [1]", "['1', 2], [1, '2']",
        "['a' => 1, 'b' => 2], ['a' => '1']", "['a' => 1, 'b' => 2], ['a' => '1'], ['a' => 1, 'b' => 3]", "['a' => 1], ['a' => 2]", "[1], 5", "['a' => null], ['a' => '']", "[0 => 'a'], [1 => 'a']", "['k' => 'v'], ['k' => 'v'], []",
        "['a' => true], ['a' => 1]", "[3 => 'x', 4 => 'y'], [3 => 'x']", "[1]",
    ]));
    out.extend(each("array_replace_recursive", &[
        "['citrus' => ['orange'], 'berries' => ['blackberry', 'raspberry']], ['citrus' => ['pineapple'], 'berries' => ['blueberry']]", "[1, 2, 3], [1 => 'b']", "[1, 2, 3], [4 => 'x']", "['a' => ['b' => 1]], ['a' => 5]",
        "['a' => 5], ['a' => ['b' => 1]]", "['a' => ['b' => ['c' => 1, 'd' => 2]]], ['a' => ['b' => ['c' => 9]]]", "[], ['a' => 1]", "['a' => 1], []", "['a' => 1], ['a' => 2], ['a' => 3]", "['a' => ['x' => 1]], ['a' => ['y' => 2]], ['a' => ['z' => 3]]",
        "[[1, 2], [3]], [[9], [8, 7]]", "['a' => [1, 2, 3]], ['a' => [9]]", "['a' => null], ['a' => ['b']]", "['a' => ['b']], ['a' => null]", "[1], 5", "5, [1]", "[1, 2]", "[]", "['a' => 'x'], ['a' => ['y']], ['a' => 'z']",
        "['x' => ['y' => ['z' => 1]]], ['x' => ['y' => []]]", "[0 => ['a']], [0 => ['b']]",
    ]));
    out.extend(each("array_udiff", &[
        "[1, 5, 3], [3, 4], @cmp", "[1, 5, 3], [], @cmp", "[], [1], @cmp", "[1, 2, 3, 4], [2], [4], @cmp", "['a' => 1, 'b' => 2], [2], @cmp", "['aa', 'b', 'ccc'], ['xx'], @lencmp", "[1], [1], @cmp", "[3, 1, 2], [1, 3], @rcmp",
        "[1], 5, @cmp", "5, [1], @cmp", "[1], [2], 'nope'", "[1], [2]", "[1]", "[1], [2], [3]", "['b', 'a'], ['a'], 'strcmp'", "[1, 2], [1.0, 2.5], @cmp", "[1, 2, 2], [1], @cmp", "['x' => 'A'], ['y' => 'a'], 'strcasecmp'",
    ]));
    out.extend(each("array_uintersect", &[
        "[1, 5, 3], [3, 4], @cmp", "[1, 5, 3], [], @cmp", "[], [1], @cmp", "[1, 2, 3, 4], [2, 3], [3, 4], @cmp", "['a' => 1, 'b' => 2], [2], @cmp", "['aa', 'b', 'ccc'], ['xx', 'y'], @lencmp", "[1], [1], @cmp",
        "['A', 'b'], ['a', 'B'], 'strcasecmp'", "[1], 5, @cmp", "[1], [2], 'nope'", "[1]", "[1, 1, 2], [1], @cmp", "[3, 1, 2], [2, 3], @rcmp", "[1], [1], [2], @cmp",
    ]));
    out.extend(each("array_diff_ukey", &[
        "['blue' => 1, 'red' => 2, 'green' => 3, 'purple' => 4], ['green' => 5, 'blue' => 6, 'yellow' => 7, 'cyan' => 8], 'strcasecmp'", "['a' => 1, 'b' => 2], ['a' => 9], 'strcmp'", "[1, 2, 3], [1 => 'x'], @cmp",
        "['a' => 1], [], 'strcmp'", "[], ['a' => 1], 'strcmp'", "['a' => 1, 'b' => 2], ['A' => 1], 'strcasecmp'", "['a' => 1, 'b' => 2], ['A' => 1], 'strcmp'", "['a' => 1], ['b' => 1], ['a' => 1], 'strcmp'", "[1], [2]", "[1], 5, 'strcmp'",
        "[1], [2], 'nope'", "[0 => 'x', 1 => 'y'], [1 => 'z'], @cmp",
    ]));
    out.extend(each("array_diff_uassoc", &[
        "['a' => 'green', 'b' => 'brown', 'c' => 'blue', 'red'], ['A' => 'green', 'yellow', 'red'], 'strcasecmp'", "['a' => 1, 'b' => 2], ['a' => 1], 'strcmp'", "['a' => 1, 'b' => 2], ['a' => 2], 'strcmp'", "[1, 2, 3], [1, 2, 3], @cmp",
        "[1, 2, 3], [3, 2, 1], @cmp", "[], [1], @cmp", "[1], [], @cmp", "['a' => '1'], ['a' => 1], 'strcmp'", "['a' => 1], ['b' => 1], 'strcmp'", "[1], 5, @cmp", "[1], [2]", "[1], [2], 'nope'",
    ]));
    out.extend(each("array_intersect_uassoc", &[
        "['a' => 'green', 'b' => 'brown', 'c' => 'blue', 'red'], ['a' => 'GREEN', 'B' => 'brown', 'yellow', 'red'], 'strcasecmp'", "['a' => 1, 'b' => 2], ['a' => 1], 'strcmp'", "['a' => 1, 'b' => 2], ['a' => 2], 'strcmp'",
        "[1, 2, 3], [1, 2, 3], @cmp", "[1, 2, 3], [3, 2, 1], @cmp", "[], [1], @cmp", "[1], [], @cmp", "['a' => '1'], ['a' => 1], 'strcmp'", "['a' => 1], ['b' => 1], 'strcmp'", "[1, 2], [1, 2], [1], @cmp", "[1], 5, @cmp", "[1], [2]",
    ]));
    out.extend([
        by_ref("array_walk_recursive", "[1, 2, 3]", "@bump"), by_ref("array_walk_recursive", "[1, [2, [3, 4]], 5]", "@bump"), by_ref("array_walk_recursive", "['a' => 1, 'b' => ['c' => 2, 'd' => 'x']]", "@bump"),
        by_ref("array_walk_recursive", "[]", "@bump"), by_ref("array_walk_recursive", "[[], [[]]]", "@bump"), by_ref("array_walk_recursive", "5", "@bump"), by_ref("array_walk_recursive", "[1]", "'nope'"),
        by_ref("array_walk_recursive", "[1, [2]]", "@ident"), by_ref("array_walk_recursive", "[1, [2]]", "@bump, 'extra'"), by_ref("array_walk_recursive", "[1, [2]]", ""), by_ref("array_walk_recursive", "[1, [2]]", "@throws"),
        by_ref("array_walk_recursive", "[[1, 2], [3, [4, [5]]]]", "@bump"), by_ref("array_walk_recursive", "[1.5, true, null, 'a']", "@bump"),
    ]);
    out
}
