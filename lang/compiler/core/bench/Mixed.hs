-- The Haskell side of examples/mixed.rz: strict, plain IO. ghc -O2 -threaded; prints the answer, and nanoseconds on stderr.
{-# LANGUAGE BangPatterns #-}
import Data.Functor ((<&>))
import Control.Monad
import System.IO
import GHC.Clock
go :: Int -> Int -> IO Int
go 0 !x = pure x
go k !x = (pure x <&> (\v -> if v < 1000 then v * 3 + 1 else v - 997)) >>= \y -> go (k - 1) (y + 1)
main :: IO ()
main = do
  replicateM_ 6 (go 1000000 0 >>= print)
  replicateM_ 5 $ do { s <- getMonotonicTimeNSec; go 1000000 0 >>= print; e <- getMonotonicTimeNSec; hPrint stderr (e - s) }
