<?php

namespace Cases;

class MiniCollection implements \ArrayAccess, \IteratorAggregate
{
    public function __construct(protected $items = [])
    {
    }

    public function partition($callback)
    {
        $passed = [];
        $failed = [];
        foreach ($this->items as $key => $item) {
            if ($callback($item, $key)) {
                $passed[$key] = $item;
            } else {
                $failed[$key] = $item;
            }
        }
        return new static([new static($passed), new static($failed)]);
    }

    public function splice($offset, $length = null, $replacement = [])
    {
        if (func_num_args() === 1) {
            return new static(array_splice($this->items, $offset));
        }
        return new static(array_splice($this->items, $offset, $length, $replacement));
    }

    public function collapse()
    {
        $results = [];
        foreach ($this->items as $values) {
            if ($values instanceof self) {
                $results[] = $values->all();
            } elseif (is_array($values)) {
                $results[] = $values;
            }
        }
        return new static(array_merge([], ...$results));
    }

    public function all()
    {
        return $this->items;
    }

    public function offsetExists($k): bool { return isset($this->items[$k]); }
    public function offsetGet($k): mixed { return $this->items[$k]; }
    public function offsetSet($k, $v): void { $this->items[$k] = $v; }
    public function offsetUnset($k): void { unset($this->items[$k]); }
    public function getIterator(): \Iterator { return new \ArrayIterator($this->items); }
}

class SpliceCollapse
{
    public function run()
    {
        $providers = (new MiniCollection(['Illuminate\A', 'App\X', 'Illuminate\B', 'App\Y']))
            ->partition(fn ($p) => str_starts_with($p, 'Illuminate\\'));
        $providers->splice(1, 0, [['Pkg\One', 'Pkg\Two']]);
        $flat = $providers->collapse()->all();
        $plain = [1, 2, 3];
        $removed = array_splice($plain, 1, 0, [['x', 'y']]);
        $plain2 = ['a', 'b', 'c'];
        array_splice($plain2, 1, 1, 'z');
        return [array_values($flat), $plain, $removed, $plain2];
    }
}
