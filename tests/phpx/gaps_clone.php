<?php

namespace Cases;

class Point
{
    public $x = 1;
    public $tags = ['a'];
}

class CloneCase
{
    public function run()
    {
        $a = new Point();
        $b = clone $a;
        $b->x = 5;
        $b->tags[] = 'b';
        $c = $a;
        $c->x = 9;
        return [$a->x, $b->x, $a->tags, $b->tags, $c === $a, $b === $a];
    }
}
