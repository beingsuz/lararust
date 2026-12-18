<?php

namespace Cases;

class VisBase
{
    private $secret = 's';
    protected $shared = 'p';
    public $open = 'o';
}

class VisChild extends VisBase
{
    private $own = 'c';

    public function __construct(protected int $count = 2, private ?string $tag = null)
    {
    }

    public function inside()
    {
        return array_keys(get_object_vars($this));
    }
}

class Visibility
{
    public function run()
    {
        $child = new VisChild();
        $data = serialize($child);
        $back = unserialize($data);
        return [str_replace("\0", '~', $data), $back == $child, str_replace("\0", '~', serialize(new VisBase())), print_r($child, true), json_encode($child), array_keys(get_object_vars($child)), $child->inside(), json_encode(new \DateTime('2020-01-01 00:00:00', new \DateTimeZone('UTC')))];
    }
}
