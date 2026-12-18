<?php

namespace Cases;

function tapIt($value, $callback)
{
    $callback($value);
    return $value;
}

class ArrowByrefTap
{
    public function run()
    {
        $hash = 'h1';
        $tapped = tapIt([], fn (&$stack) => $stack[$hash] = 5);
        $tapped2 = tapIt(['a' => 1], function (&$s) use ($hash) { $s[$hash] = 6; });
        return [$tapped, $tapped2];
    }
}
