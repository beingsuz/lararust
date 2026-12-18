<?php

namespace Cases;

class NsResults
{
    public function getCategories()
    {
        return new NsCollection([1, 2]);
    }
}

class NsCollection
{
    public function __construct(public array $items)
    {
    }

    public function map($f)
    {
        return new NsCollection(array_map($f, $this->items));
    }

    public function sum()
    {
        return array_sum($this->items);
    }
}

class NullsafeChain
{
    public function run()
    {
        $results = null;
        $a = $results?->getCategories()->map(fn ($x) => $x * 2)->items;
        $results = new NsResults();
        $b = $results?->getCategories()->map(fn ($x) => $x * 2)->items;
        $none = null;
        $c = $none?->x['k'];
        $d = $none?->foo()?->bar() ?? 'fallback';
        $e = strlen($none?->name ?? 'abc');
        return [$a, $b, $c, $d, $e, $results?->getCategories()->sum()];
    }
}
