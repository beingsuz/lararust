<?php

namespace Cases;

class InterpEval
{
    private $base = 10;

    public function run()
    {
        $x = 2;
        $sum = eval('return $x + $this->base;');
        eval('$y = $x * 3; $list = array_map(fn($v) => $v + $x, [1, 2]);');
        return [$sum, $y, $list];
    }
}
