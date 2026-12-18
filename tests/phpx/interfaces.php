<?php

namespace Cases;

class Bag implements \ArrayAccess, \Countable, \IteratorAggregate
{
    private $items = [];

    public function offsetExists($key): bool
    {
        return isset($this->items[$key]);
    }

    public function offsetGet($key): mixed
    {
        return $this->items[$key] ?? null;
    }

    public function offsetSet($key, $value): void
    {
        if ($key === null) {
            $this->items[] = $value;
        } else {
            $this->items[$key] = $value;
        }
    }

    public function offsetUnset($key): void
    {
        unset($this->items[$key]);
    }

    public function count(): int
    {
        return count($this->items);
    }

    public function getIterator(): \Iterator
    {
        return new \ArrayIterator($this->items);
    }
}

class Countdown implements \Iterator
{
    private $n;

    public function __construct(private $from)
    {
        $this->n = $from;
    }

    public function current(): mixed
    {
        return $this->n;
    }

    public function key(): mixed
    {
        return $this->from - $this->n;
    }

    public function next(): void
    {
        $this->n--;
    }

    public function rewind(): void
    {
        $this->n = $this->from;
    }

    public function valid(): bool
    {
        return $this->n > 0;
    }
}

class Interfaces
{
    public function run()
    {
        $bag = new Bag();
        $bag['a'] = 1;
        $bag[] = 2;
        $bag['b'] = 3;
        unset($bag['b']);
        $seen = [];
        foreach ($bag as $k => $v) {
            $seen[] = "$k=$v";
        }
        $down = [];
        foreach (new Countdown(3) as $k => $v) {
            $down[] = "$k:$v";
        }
        return [count($bag), $bag['a'], isset($bag['b']), isset($bag['a']), $seen, $down, iterator_to_array(new Countdown(2))];
    }
}
