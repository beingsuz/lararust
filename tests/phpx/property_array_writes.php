<?php

namespace Cases;

class PropertyArrayWrites
{
    private array $items = [];
    public array $nested = ['a' => ['b' => []]];

    public function run()
    {
        for ($i = 0; $i < 20000; $i++) {
            $this->items[] = $i;
            $this->items[count($this->items) - 1] += 1;
        }
        $copy = $this->items;
        $this->items[0] = 'changed';
        $this->nested['a']['b'][] = count($this->nested['a']['b']);
        $this->nested['a']['c'] = $this->nested['a'];
        $this->items['k'] = $this->items[1];
        return [count($this->items), $copy[0], $this->items[0], $this->items['k'], $this->nested, array_sum(array_slice($copy, 0, 10))];
    }
}
