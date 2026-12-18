<?php

namespace Cases;

class StampedDate extends \DateTimeImmutable
{
    public $label = 'x';
}

class NativeProps
{
    public function run()
    {
        $d = new \DateTime('2024-03-05 10:20:30', new \DateTimeZone('Europe/Paris'));
        $s = new StampedDate('2020-01-02 03:04:05', new \DateTimeZone('UTC'));
        return [
            json_encode($d),
            get_object_vars($d),
            (array) new \DateTimeZone('UTC'),
            get_object_vars(new \ArrayIterator([1])),
            json_encode($s),
        ];
    }
}
