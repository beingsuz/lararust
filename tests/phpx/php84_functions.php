<?php

namespace Cases;

class Php84Functions
{
    public function run()
    {
        $data = ['a' => 1, 'b' => 4, 'c' => 9];
        $out = [
            array_find($data, fn ($v) => $v > 3), array_find_key($data, fn ($v, $k) => $k === 'c'),
            array_find($data, fn ($v) => $v > 100), array_any($data, fn ($v) => $v === 4),
            array_all($data, fn ($v) => $v > 0), array_all([], fn () => false),
            json_validate('{"a":1}'), json_validate('{bad'),
        ];
        foreach (['a', 'z', 'Az', 'zz', 'a9', 'Zz', '9', '99'] as $s) {
            $out[] = str_increment($s);
        }
        foreach (['b', 'aa', 'Ba', '10', 'a0', 'Aa'] as $s) {
            $out[] = str_decrement($s);
        }
        try {
            str_decrement('a');
        } catch (\ValueError $e) {
            $out[] = $e->getMessage();
        }
        return $out;
    }
}
