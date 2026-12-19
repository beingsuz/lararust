<?php

namespace Cases;

class ByrefSynth
{
    public function set(&$target, $key, $value)
    {
        $target[$key] = $value;
    }

    public static function staticSet(&$target, $key, $value)
    {
        $target[$key] = $value;
    }
}

class DynamicMethodByref
{
    public function run()
    {
        $synth = new ByrefSynth();
        $target = [];
        $method = 'set';
        $synth->$method($target, 'a', 1);
        $synth->{'set'}($target, 'b', 2);
        $static = 'staticSet';
        ByrefSynth::$static($target, 'c', 3);
        [$synth, 'set']($target, 'd', 4);
        return $target;
    }
}
