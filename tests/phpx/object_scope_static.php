<?php

namespace Cases;

class ScopeReq
{
    public static $label = 'req';
    const KIND = 'k';

    public static function make($x)
    {
        return static::class . ':' . $x;
    }
}

class ScopeSubReq extends ScopeReq
{
    public static $label = 'sub';
}

class ObjectScopeStatic
{
    public function run()
    {
        $r = new ScopeSubReq();
        $name = ScopeReq::class;
        return [$r::make(1), $r::$label, $r::KIND, $name::make(2), $name::$label, $name::KIND];
    }
}
