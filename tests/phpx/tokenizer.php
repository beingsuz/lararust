<?php

namespace Cases;

class Tokenizer
{
    private function dump($code)
    {
        $out = [];
        foreach (token_get_all($code) as $t) {
            $out[] = is_array($t) ? [token_name($t[0]), $t[1], $t[2]] : $t;
        }
        return $out;
    }

    public function run()
    {
        $samples = [
            "<div>\n  <?php if(\$a): ?>\n<b>{{ \$x }}</b>\n<?php endif; ?>\n</div>",
            "<?php echo \$user->name ?? 'guest'; ?>tail",
            "<?= e(\$a['k']) ?>\n<p>x</p>",
            "<?php\nnamespace App\\X;\nuse Foo\\Bar as Baz;\n\$f = fn(\$x) => \$x * 2.5e3 + 0x1F + 1_000;\n// c\n# h\n/* b */\n/** d */\n",
            "<?php \$s = \"hi \$name and {\$obj->p['k']} \${v} \$arr[0] \$o->q\"; \$t = (int) \$s . (string)\$u;",
            "<?php \$h = <<<EOT\n  a \$b\n  c\n  EOT;\n\$n = <<<'N'\nraw \$x\nN;\n",
            "<?php class A { public function __construct(private readonly int \$x = 1) {} } \$a::class; \$b?->c(...\$d); yield from \$g; \\strlen('x'); namespace\\f();",
            "<?php if (\$a === \$b && \$c !== \$d || \$e <=> \$f) { \$g ??= [1 => 2]; \$h &= \$i; \$j = &\$k; } #[Attr]\nfunction f() {}",
            "plain html only",
        ];
        return array_map(fn ($s) => $this->dump($s), $samples);
    }
}
