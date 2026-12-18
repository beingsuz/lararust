<?php

namespace Cases;

class ClosureNamedCall
{
    public function run()
    {
        $f = function ($query, $search = 'd', ...$rest) {
            return [$query, $search, $rest];
        };
        $g = fn ($a, $b = 2) => $a . $b;
        return [
            call_user_func_array($f, ['query' => 'q']),
            call_user_func_array($f, ['search' => 's', 'query' => 'q', 'extra' => 1]),
            $f(...['query' => 'Q']),
            $g(b: 5, a: 'x'),
            call_user_func_array($g, ['a' => 'z']),
        ];
    }
}
