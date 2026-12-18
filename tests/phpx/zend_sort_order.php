<?php

namespace Cases;

class ZendSortOrder
{
    public function run()
    {
        $out = [];
        foreach ([2, 3, 4, 5, 6, 7, 9, 16, 17, 33, 70] as $n) {
            $items = range(1, $n);
            $core = array_map(fn ($i) => $i % 3 === 0, $items);
            $byCore = $items;
            usort($byCore, fn ($a) => $core[$a - 1] ? 1 : -1);
            $always = $items;
            usort($always, fn () => 1);
            $never = $items;
            usort($never, fn () => -1);
            $mod = $items;
            usort($mod, fn ($a, $b) => ($a % 4) <=> ($b % 4));
            $out[$n] = [$byCore, $always, $never, $mod];
        }
        $words = ['pear', 'Apple', 'fig', 'apple', 'banana', 'Fig', 'cherry'];
        $s = $words;
        sort($s);
        $a = array_flip($words);
        asort($a);
        $k = $a;
        uksort($k, fn ($x, $y) => strlen($x) - strlen($y));
        $out['words'] = [$s, $a, $k];
        return $out;
    }
}
