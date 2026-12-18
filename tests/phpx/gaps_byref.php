<?php

namespace Cases;

class ByRef
{
    public function run()
    {
        $list = [1, 2, 3];
        foreach ($list as &$n) {
            $n = $n * 2;
        }
        unset($n);
        $value = 5;
        $this->addTen($value);
        $nested = ['a' => ['x' => 1], 'b' => ['x' => 2]];
        array_walk($nested, function (&$item, $key) {
            $item['x'] += 100;
            $item['key'] = $key;
        });
        $rows = [['p' => 1], ['p' => 2]];
        foreach ($rows as $i => &$row) {
            if ($i === 1) {
                break;
            }
            $row['p'] = 0;
        }
        unset($row);
        return [$list, $value, $nested, $rows, @$list[99]];
    }

    private function addTen(&$v)
    {
        $v += 10;
    }
}
