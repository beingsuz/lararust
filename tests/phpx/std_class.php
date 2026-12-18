<?php

namespace Cases;

class StdClassCase
{
    public function run()
    {
        $o = new \stdClass();
        $o->a = 1;
        $o->list[] = 'x';
        $j = json_decode('{"b":2}');
        $cast = (object) ['c' => 3];
        return [get_class($o), $o instanceof \stdClass, json_encode($o), $j instanceof \stdClass, $j->b, $cast->c, isset($o->missing), get_object_vars($o)];
    }
}
