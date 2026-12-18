<?php

namespace Cases;

use function Lararust\Paths\join_parts;
use function Lararust\Paths\join_parts as joinAlias;

require_once __DIR__ . '/inc/ns_functions.php';

class UseFunction
{
    public function run()
    {
        return [join_parts('a', 'b', 'c'), joinAlias('x'), \Lararust\Paths\join_parts('q', 'r'), array_map(join_parts(...), ['m', 'n']), array_map(strtoupper(...), ['k'])];
    }
}
