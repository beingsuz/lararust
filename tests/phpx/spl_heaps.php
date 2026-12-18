<?php

namespace Cases;

class ByFirst extends \SplHeap
{
    public $calls = 0;

    protected function compare($a, $b): int
    {
        $this->calls++;
        return $b[0] <=> $a[0];
    }
}

class LoggedMax extends \SplMaxHeap
{
    public static $log = [];

    protected function compare($a, $b): int
    {
        self::$log[] = $a . ':' . $b;
        return parent::compare($a, $b);
    }
}

class Reversed extends \SplMinHeap
{
    protected function compare($a, $b): int
    {
        return $a <=> $b;
    }
}

class Bomb extends \SplMinHeap
{
    public $armed = false;

    protected function compare($a, $b): int
    {
        if ($this->armed) {
            throw new \DomainException('boom');
        }
        return parent::compare($a, $b);
    }
}

class ByLength extends \SplPriorityQueue
{
    public function compare($a, $b): int
    {
        return strlen($b) <=> strlen($a);
    }
}

class Fuse extends \SplPriorityQueue
{
    public $armed = false;

    public function compare($a, $b): int
    {
        if ($this->armed) {
            throw new \LogicException('fuse');
        }
        return parent::compare($a, $b);
    }
}

class SplHeapBasics extends SplBase
{
    public function run()
    {
        $out = [];
        $min = new \SplMinHeap();
        $max = new \SplMaxHeap();
        $out[] = [$min->count(), $min->isEmpty(), $min->isCorrupted(), $min->valid(), $min->current(), $min->key()];
        $out[] = self::attempt(fn() => $min->extract());
        $out[] = self::attempt(fn() => $min->top());
        foreach ([5, 1, 9, 3, 7, 1, 8, 2, 6, 4] as $n) {
            $out[] = $min->insert($n);
            $max->insert($n);
        }
        $out[] = [$min->count(), $min->top(), $max->top(), $min->current(), $min->key(), $max->key()];
        $out[] = [$min->extract(), $max->extract(), $min->count()];
        $out[] = [$min->valid(), $min->isEmpty()];
        $out[] = self::drain($min);
        $out[] = [$min->count(), $min->valid(), $min->current()];
        $out[] = self::drain($max);
        $out[] = $max->count();
        $words = new \SplMinHeap();
        foreach (['pear', 'apple', 'fig', 'Banana', '10', '9', 'apple2'] as $w) {
            $words->insert($w);
        }
        $out[] = self::drain($words);
        $mixed = new \SplMaxHeap();
        foreach ([1.5, '2', 3, true, null, 0, '10', 'abc'] as $w) {
            $mixed->insert($w);
        }
        $out[] = array_map(fn($p) => var_export($p[1], true), self::drain($mixed));
        $arrays = new \SplMinHeap();
        foreach ([[2, 'b'], [1, 'z'], [1, 'a'], [3]] as $w) {
            $arrays->insert($w);
        }
        $out[] = self::drain($arrays);
        $out[] = self::attempt(fn() => new \SplHeap());
        $out[] = [$min instanceof \Iterator, $min instanceof \Countable, $min instanceof \SplHeap, $min instanceof \Traversable];
        $manual = new \SplMinHeap();
        foreach ([4, 2, 8] as $n) {
            $manual->insert($n);
        }
        $manual->rewind();
        $steps = [];
        while ($manual->valid()) {
            $steps[] = [$manual->key(), $manual->current()];
            $manual->next();
        }
        $out[] = $steps;
        $manual->next();
        $out[] = $manual->count();
        $out[] = count($manual);
        return $out;
    }
}

class SplHeapUserCompare extends SplBase
{
    public function run()
    {
        $h = new ByFirst();
        $rows = [[3, 'c1'], [1, 'a1'], [2, 'b1'], [3, 'c2'], [1, 'a2'], [2, 'b2'], [3, 'c3'], [1, 'a3']];
        foreach ($rows as $row) {
            $h->insert($row);
        }
        $out = [$h->count(), $h->top()];
        $drained = array_map(fn($p) => $p[1][1], self::drain($h));
        $out[] = $drained;
        $out[] = $h->calls > 0;
        $r = new Reversed();
        foreach ([3, 1, 2] as $n) {
            $r->insert($n);
        }
        $out[] = array_map(fn($p) => $p[1], self::drain($r));
        $log = new LoggedMax();
        foreach ([4, 8, 2, 9, 1, 7] as $n) {
            $log->insert($n);
        }
        $log->extract();
        $log->extract();
        $out[] = LoggedMax::$log;
        $ties = new ByFirst();
        for ($i = 0; $i < 40; $i++) {
            $ties->insert([($i * 7) % 5, $i]);
        }
        $order = [];
        while (!$ties->isEmpty()) {
            $order[] = $ties->extract()[1];
        }
        $out[] = $order;
        return $out;
    }
}

class SplHeapCorruption extends SplBase
{
    public function run()
    {
        $h = new Bomb();
        foreach ([5, 3, 8] as $n) {
            $h->insert($n);
        }
        $h->armed = true;
        $out = [];
        $out[] = self::attempt(fn() => $h->insert(1));
        $out[] = $h->isCorrupted();
        $out[] = $h->count();
        $out[] = self::attempt(fn() => $h->insert(2));
        $out[] = self::attempt(fn() => $h->extract());
        $out[] = self::attempt(fn() => $h->top());
        $h->armed = false;
        $out[] = self::attempt(fn() => $h->top());
        $out[] = $h->recoverFromCorruption();
        $out[] = $h->isCorrupted();
        $out[] = $h->count();
        $out[] = self::attempt(fn() => $h->top());
        $h2 = new Bomb();
        foreach ([5, 3, 8, 1] as $n) {
            $h2->insert($n);
        }
        $h2->armed = true;
        $out[] = self::attempt(fn() => $h2->extract());
        $out[] = [$h2->isCorrupted(), $h2->count()];
        $q = new Fuse();
        $q->insert('a', 1);
        $q->insert('b', 2);
        $q->armed = true;
        $out[] = self::attempt(fn() => $q->insert('c', 3));
        $out[] = [$q->isCorrupted(), $q->count()];
        $out[] = self::attempt(fn() => $q->top());
        $out[] = self::attempt(fn() => $q->extract());
        return $out;
    }
}

class SplPriorityQueueCases extends SplBase
{
    public function run()
    {
        $q = new \SplPriorityQueue();
        $out = [$q->getExtractFlags(), $q->count(), $q->isEmpty(), $q->valid(), $q->current(), $q->key()];
        $out[] = self::attempt(fn() => $q->extract());
        $out[] = self::attempt(fn() => $q->top());
        $out[] = [\SplPriorityQueue::EXTR_DATA, \SplPriorityQueue::EXTR_PRIORITY, \SplPriorityQueue::EXTR_BOTH];
        foreach ([['a', 3], ['b', 1], ['c', 3], ['d', 2], ['e', 3], ['f', 1], ['g', 2], ['h', 3]] as [$d, $p]) {
            $out[] = $q->insert($d, $p);
        }
        $out[] = [$q->count(), $q->top(), $q->current(), $q->key()];
        $out[] = $q->setExtractFlags(\SplPriorityQueue::EXTR_BOTH);
        $out[] = [$q->getExtractFlags(), $q->top(), $q->current()];
        $out[] = $q->setExtractFlags(\SplPriorityQueue::EXTR_PRIORITY);
        $out[] = [$q->top(), $q->extract(), $q->count()];
        $q->setExtractFlags(\SplPriorityQueue::EXTR_DATA);
        $out[] = self::attempt(fn() => $q->setExtractFlags(0));
        $out[] = self::attempt(fn() => $q->setExtractFlags(4));
        $out[] = $q->setExtractFlags(7);
        $q->setExtractFlags(1);
        $out[] = self::drain($q);
        $out[] = $q->count();
        $arr = new \SplPriorityQueue();
        $arr->setExtractFlags(\SplPriorityQueue::EXTR_BOTH);
        $arr->insert('x', [1, 2]);
        $arr->insert('y', [1, 3]);
        $arr->insert('z', [0, 9]);
        $out[] = self::drain($arr);
        $big = new \SplPriorityQueue();
        for ($i = 0; $i < 60; $i++) {
            $big->insert('i' . $i, $i % 4);
        }
        $order = [];
        while ($big->valid()) {
            $order[] = $big->extract();
        }
        $out[] = $order;
        $len = new ByLength();
        foreach (['ccc', 'a', 'bb', 'dd', 'e', 'fff'] as $i => $w) {
            $len->insert($i, $w);
        }
        $out[] = self::drain($len);
        $plain = new \SplPriorityQueue();
        $out[] = [$plain->compare(1, 2), $plain->compare(2, 1), $plain->compare('a', 'a')];
        $str = new \SplPriorityQueue();
        $str->insert('low', 'a');
        $str->insert('high', 'z');
        $out[] = [$str->extract(), $str->extract()];
        $out[] = [$str instanceof \Iterator, $str instanceof \Countable];
        $out[] = self::attempt(fn() => serialize($plain));
        $out[] = self::attempt(fn() => serialize(new \SplMinHeap()));
        return $out;
    }
}

class SplHeapMisc extends SplBase
{
    public function run()
    {
        $h = new \SplMinHeap();
        foreach ([3, 1, 2] as $n) {
            $h->insert($n);
        }
        $copy = clone $h;
        $copy->extract();
        $out = [$h->count(), $copy->count()];
        $q = new \SplPriorityQueue();
        $q->insert('a', 1);
        $c = clone $q;
        $c->insert('b', 2);
        $out[] = [$q->count(), $c->count(), $c->top(), $q->top()];
        $r = new Reversed();
        foreach ([1, 3, 2] as $n) {
            $r->insert($n);
        }
        $out[] = [$r->top(), $r->extract(), $r->top()];
        $out[] = $h->__debugInfo();
        $out[] = array_keys($q->__debugInfo());
        return $out;
    }
}
