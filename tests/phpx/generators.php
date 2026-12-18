<?php

namespace Cases;

class Generators
{
    private $log = [];

    private function numbers($limit)
    {
        for ($i = 1; $i <= $limit; $i++) {
            $this->log[] = "produce $i";
            yield $i * 10;
        }
        return 'done';
    }

    private function keyed()
    {
        yield 'a' => 1;
        yield 'b' => 2;
        yield from ['c' => 3, 'd' => 4];
    }

    private function echoer()
    {
        $received = [];
        while (count($received) < 2) {
            $received[] = yield count($received);
        }
        return $received;
    }

    public function run()
    {
        $collected = [];
        foreach ($this->numbers(3) as $k => $v) {
            $this->log[] = "consume $k:$v";
            $collected[] = $v;
        }
        $gen = $this->numbers(2);
        foreach ($gen as $v) {
        }
        $keys = [];
        foreach ($this->keyed() as $k => $v) {
            $keys[] = "$k$v";
        }
        $e = $this->echoer();
        $first = $e->current();
        $second = $e->send('x');
        $e->send('y');
        return [$collected, $this->log, $gen->getReturn(), $keys, $first, $second, $e->getReturn(), $e->valid()];
    }
}
