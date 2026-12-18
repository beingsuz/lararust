<?php

namespace Cases;

use function Cases\Helpers\{once, strlen};

require_once __DIR__ . '/inc/imported_once.php';

class ImportedFunctionShadow
{
    public function run()
    {
        $h = once(fn ($a, $b) => $a + $b);
        return [$h(2, 3), $h(4, 5), strlen('abc'), \strlen('abc'), Helpers\strlen('x')];
    }
}
