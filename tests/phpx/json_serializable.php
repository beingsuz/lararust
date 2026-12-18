<?php

namespace Cases;

enum JsonSuit: string
{
    case Hearts = 'H';
}

enum JsonPlain
{
    case One;
}

class JsonPoint implements \JsonSerializable
{
    public function __construct(private int $x, private int $y)
    {
    }

    public function jsonSerialize(): mixed
    {
        return ['x' => $this->x, 'y' => $this->y, 'suit' => JsonSuit::Hearts];
    }
}

class JsonBroken implements \JsonSerializable
{
    public function jsonSerialize(): mixed
    {
        throw new \RuntimeException('nope');
    }
}

class JsonSerializableCase
{
    public function run()
    {
        $out = [json_encode([new JsonPoint(1, 2), 'nested' => ['p' => new JsonPoint(3, 4)]]), json_encode(JsonSuit::Hearts)];
        $out[] = json_encode(JsonPlain::One);
        $out[] = json_last_error();
        try {
            json_encode(new JsonBroken());
        } catch (\RuntimeException $e) {
            $out[] = $e->getMessage();
        }
        return $out;
    }
}
