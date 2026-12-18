<?php

namespace Cases;

class Basics
{
    private array $items = ['b' => 2, 'a' => 1];

    public function run()
    {
        $out = [];
        foreach ($this->items as $k => $v) {
            $out[] = "$k=$v";
        }
        $total = 0;
        for ($i = 0; $i < 5; $i++) {
            if ($i === 3) {
                continue;
            }
            $total += $i;
        }
        $fn = fn ($x) => $x * $total;
        $mapped = array_map($fn, [1, 2, 3]);
        $label = match (true) {
            $total > 100 => 'big',
            $total > 5 => 'medium',
            default => 'small',
        };
        try {
            throw new \RuntimeException('boom', 7);
        } catch (\RuntimeException $e) {
            $caught = $e->getMessage() . ':' . $e->getCode();
        }
        return [$out, $total, $mapped, $label, $caught, $this->helper(b: 3), 1.5 + 1, '10' + 5, null ?? 'fallback'];
    }

    private function helper($a = 1, $b = 2)
    {
        return $a * 10 + $b;
    }
}
