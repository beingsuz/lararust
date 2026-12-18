<?php

namespace Cases;

class SplInterop extends SplBase
{
    public function run()
    {
        $q = new \SplQueue();
        foreach ([3, 1, 2] as $n) {
            $q->enqueue($n);
        }
        $out = [];
        $out[] = iterator_to_array($q);
        $out[] = iterator_count($q);
        $out[] = array_map(fn($x) => $x * 2, iterator_to_array($q, false));
        $out[] = [method_exists($q, 'enqueue'), method_exists($q, 'dequeue'), method_exists($q, 'nope'), method_exists('SplStack', 'push')];
        $out[] = [is_callable([$q, 'push'])];
        call_user_func([$q, 'push'], 9);
        call_user_func_array([$q, 'push'], [10]);
        $push = $q->push(...);
        $push(11);
        $out[] = iterator_to_array($q, false);
        $out[] = [is_countable($q), is_iterable($q), $q instanceof \Traversable];
        $heap = new \SplMinHeap();
        foreach ([5, 2, 8] as $n) {
            $heap->insert($n);
        }
        $out[] = iterator_to_array($heap);
        $out[] = [is_countable($heap), is_iterable($heap)];
        $store = new \SplObjectStorage();
        $objs = [new Listener('p'), new Listener('q')];
        foreach ($objs as $i => $o) {
            $store[$o] = $i;
        }
        $pairs = [];
        foreach ($store as $i => $o) {
            $pairs[] = [$i, $o->id, $store[$o]];
        }
        $out[] = $pairs;
        $out[] = array_map(fn($o) => $o->id, iterator_to_array($store));
        $out[] = [get_class($store), method_exists($store, 'attach'), $store instanceof \Countable];
        $fixed = \SplFixedArray::fromArray([4, 5, 6]);
        $out[] = iterator_to_array($fixed);
        $out[] = array_sum($fixed->toArray());
        [$x, $y] = $fixed->toArray();
        $out[] = [$x, $y, count($fixed), iterator_count($fixed)];
        $out[] = [is_countable($fixed), is_iterable($fixed)];
        $out[] = array_values(array_filter(class_implements('SplQueue'), fn($i) => true)) == array_values(class_implements('SplQueue'));
        $out[] = in_array('Iterator', class_implements('SplObjectStorage'));
        return $out;
    }
}
