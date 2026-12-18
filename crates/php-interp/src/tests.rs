use std::cell::RefCell;

use php_rt::{Ctx, Value, VarTable};

use crate::host::{Host, host};

thread_local! {
    static OUT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn capture(text: &str) {
    OUT.with(|out| out.borrow_mut().push_str(text));
}

fn install() {
    let mut test_host: Host = host();
    test_host.echo = capture;
    crate::set_host(test_host);
    OUT.with(|out| out.borrow_mut().clear());
}

fn output() -> String {
    OUT.with(|out| std::mem::take(&mut *out.borrow_mut()))
}

fn render(code: &str, vars: &[(&str, Value)]) -> String {
    install();
    let table = VarTable::new();
    for (name, value) in vars {
        table.bind(name, value.clone());
    }
    let dir = std::env::temp_dir().join(format!("php-interp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("dir");
    let path = dir.join(format!("{:x}.php", code.len() * 31 + code.bytes().map(usize::from).sum::<usize>()));
    std::fs::write(&path, code).expect("write");
    php_rt::class::block_on(crate::run_file(&path.display().to_string(), Ctx::for_static("", ""), table)).expect("run");
    output()
}

fn eval(code: &str) -> Value {
    install();
    php_rt::class::block_on(crate::eval(code, Ctx::for_static("", ""), VarTable::new())).expect("eval")
}

#[test]
fn inline_html_and_alternative_if() {
    let code = "<ul>\n<?php if ($show): ?>\n  <li><?php echo htmlspecialchars($name); ?></li>\n<?php elseif ($other): ?>\nother\n<?php else: ?>\nnone\n<?php endif; ?>\n</ul>\n";
    assert_eq!(render(code, &[("show", Value::Bool(true)), ("name", Value::from("a<b"))]), "<ul>\n  <li>a&lt;b</li>\n</ul>\n");
    assert_eq!(render(code, &[("show", Value::Bool(false)), ("other", Value::Bool(true))]), "<ul>\nother\n</ul>\n");
    assert_eq!(render(code, &[]), "<ul>\nnone\n</ul>\n");
}

#[test]
fn alternative_loops_and_short_echo() {
    let code = "<?php foreach ($items as $k => $v): ?>[<?= $k ?>=<?= $v ?>]<?php endforeach; ?>\n<?php for ($i = 0; $i < 3; $i++): ?><?= $i ?><?php endfor; ?>|<?php while ($i > 0): $i--; ?>w<?php endwhile; ?>";
    let items = php_rt::arr!["a" => 1, "b" => 2];
    assert_eq!(render(code, &[("items", items)]), "[a=1][b=2]012|www");
}

#[test]
fn switch_with_alternative_syntax() {
    let code = "<?php switch ($x): ?>\n<?php case 1: ?>one<?php break; ?>\n<?php case 2: ?>two<?php default: ?>dflt<?php endswitch; ?>";
    assert_eq!(render(code, &[("x", Value::Int(1))]), "one");
    assert_eq!(render(code, &[("x", Value::Int(2))]), "twodflt");
    assert_eq!(render(code, &[("x", Value::Int(9))]), "dflt");
}

#[test]
fn dynamic_variables_and_extract() {
    let code = "<?php extract(['a' => 1, 'b' => 2]); foreach (['a', 'c'] as $__key) { $$__key = $$__key ?? 'd'; } echo $a, $b, $c, count(get_defined_vars()), implode(',', array_keys(compact('a', 'c')));";
    assert_eq!(render(code, &[]), "12d4a,c");
}

#[test]
fn closures_bind_by_value_and_reference() {
    let code = r#"<?php
$n = 1; $total = 0;
$add = function ($x) use ($n, &$total) { $total += $x + $n; return $total; };
$n = 100;
$add(2); $add(3);
$double = fn($v) => $v * 2 + $n;
echo $total, ' ', implode(',', array_map($double, [1, 2])), ' ', (static fn() => 7)();
$counter = function () { static $c = 0; return ++$c; };
$counter(); echo ' ', $counter();
"#;
    assert_eq!(render(code, &[]), "7 102,104 7 2");
}

#[test]
fn references_and_destructuring() {
    let code = r#"<?php
$a = ['x' => ['y' => 1]];
$r = &$a['x']['y']; $r = 5;
foreach ($a['x'] as &$v) { $v = $v * 10; } unset($v);
[$p, [$q, $s]] = [1, [2, 3]];
['k' => $k] = ['k' => 'K'];
list(, $second) = [1, 2];
$list = [3, 1, 2]; sort($list);
preg_match('/(\d+)/', 'ab12', $m);
$a['x']['z'][] = 'new';
echo json_encode($a), $p, $q, $s, $k, $second, implode('', $list), $m[1];
"#;
    assert_eq!(render(code, &[]), "{\"x\":{\"y\":50,\"z\":[\"new\"]}}123K212312");
}

#[test]
fn strings_heredoc_match_and_try() {
    let code = r#"<?php
$o = new stdClass; $o->name = 'obj'; $arr = ['k' => 'v'];
$name = 'w';
echo "hi {$name} $arr[k] {$arr['k']} $o->name\n";
echo <<<EOT
    line $name
      indented
    EOT;
echo "\n", match (true) { false => 'no', default => 'yes' };
try { throw new Exception('boom'); } catch (RuntimeException | Exception $e) { echo ' caught ', $e->getMessage(); } finally { echo ' finally'; }
echo ' ', $missing ?? 'fallback', ' ', isset($o->name, $arr['k']) ? 'set' : 'unset', ' ', empty($arr['none']) ? 'empty' : 'full';
echo ' ', $o?->name, ' ', (int) '42abc', ' ', 7 <=> 3, ' ', 2 ** 3;
"#;
    assert_eq!(render(code, &[]), "hi w v v obj\nline w\n  indented\nyes caught boom finally fallback set empty obj 42 1 8");
}

#[test]
fn return_value_and_eval() {
    assert_eq!(eval("return 1 + 2;").to_int(), 3);
    assert_eq!(eval("$x = [1, 2, 3]; return array_sum($x) * 2;").to_int(), 12);
    install();
    let table = VarTable::new();
    table.bind("seed", Value::Int(4));
    let result = php_rt::class::block_on(crate::eval("$seed++; return $seed;", Ctx::for_static("", ""), table.clone())).expect("eval");
    assert_eq!(result.to_int(), 5);
    assert_eq!(table.get("seed").to_int(), 5);
}

#[test]
fn unsupported_declarations_error_clearly() {
    install();
    let error = php_rt::class::block_on(crate::eval("class Foo {}", Ctx::for_static("", ""), VarTable::new())).expect_err("class");
    assert!(error.message().contains("class declarations are not supported"));
}
