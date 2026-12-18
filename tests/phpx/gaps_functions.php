<?php

namespace Cases;

function double_it($x)
{
    return $x * 2;
}

class FunctionsCase
{
    public function run()
    {
        return [double_it(21), array_map('Cases\double_it', [1, 2])];
    }
}
