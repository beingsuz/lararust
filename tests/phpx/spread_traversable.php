<?php

namespace Cases;

class SpreadTarget
{
    public array $items;

    public function __construct(...$items)
    {
        $this->items = $items;
    }
}

class SpreadTraversable
{
    public static function gen(): iterable
    {
        yield 'a';
        yield 'b';
        yield 'k' => 'c';
    }

    public function run()
    {
        $object = new SpreadTarget(...array_values(iterator_to_array(self::gen(), false)));
        $direct = new SpreadTarget(...(function () { yield 1; yield 2; })());
        $merged = [...self::gen(), ...new \ArrayIterator([9, 8])];
        return [$object->items, $direct->items, $merged, max(...new \ArrayIterator([3, 7, 5]))];
    }
}
