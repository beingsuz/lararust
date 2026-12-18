<?php

namespace Cases;

class Unpacking
{
    public function run()
    {
        $args = [3, 4];
        $merged = [...[1, 2], ...$args, 'k' => 'v'];
        return [$this->sum(...$args), $this->sum(1, ...$args), max(...$args), $merged];
    }

    private function sum(...$numbers)
    {
        return array_sum($numbers);
    }
}
