<?php

namespace Cases;

class WeakKey
{
    public function __construct(public string $name)
    {
    }
}

class WeakMapCase
{
    public function run()
    {
        $map = new \WeakMap();
        $a = new WeakKey('a');
        $b = new WeakKey('b');
        $map[$a] = 1;
        $map[$b] = ['x'];
        $map[$a] = 2;
        $out = [count($map), $map[$a], isset($map[$b]), isset($map[new WeakKey('c')])];
        foreach ($map as $key => $value) {
            $out[] = [$key->name, $value];
        }
        unset($map[$b]);
        $out[] = count($map);
        try {
            $map['str'] = 1;
        } catch (\TypeError $e) {
            $out[] = $e->getMessage();
        }
        $ref = \WeakReference::create($a);
        $out[] = $ref->get() === $a;
        $out[] = $map instanceof \Countable;
        return $out;
    }
}
