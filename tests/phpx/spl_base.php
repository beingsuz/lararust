<?php

namespace Cases;

abstract class SplBase
{
    protected static function attempt($fn)
    {
        try {
            return $fn();
        } catch (\Throwable $e) {
            return get_class($e) . ': ' . $e->getMessage();
        }
    }

    protected static function drain($iterable)
    {
        $out = [];
        foreach ($iterable as $key => $value) {
            $out[] = [$key, $value];
        }
        return $out;
    }
}
